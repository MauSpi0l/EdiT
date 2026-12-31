//! E2E medido: 5.1 real en la mezcla de secuencia (buses, PDC,
//! automatización por muestra, continuidad DSP, WAV/MP4 multicanal
//! verificados por QC y ffprobe) y premix legacy retirado al
//! BusGraph nativo (inserts, ducking, loudnorm lineal, true-peak).
use douno_studio::*;
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

struct Clean(PathBuf);
impl Drop for Clean {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}
fn fixture(tag: &str) -> (PathBuf, Clean, Runner, Project) {
    let dir = std::env::temp_dir().join(format!(
        "edit-audio51-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let clean = Clean(dir.clone());
    let r = Runner::default();
    let clip = dir.join("clip.mp4");
    r.ff(
        args(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=gray:s=160x90:r=30:d=4",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000:d=4",
            "-shortest",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-c:a",
            "aac",
            "-color_primaries",
            "bt709",
            "-color_trc",
            "bt709",
            "-colorspace",
            "bt709",
            clip.to_str().unwrap(),
        ]),
        None,
        false,
    )
    .unwrap();
    let music = dir.join("music.wav");
    r.ff(
        args(&[
            "-f",
            "lavfi",
            "-i",
            "sine=f=110:r=48000:d=8",
            music.to_str().unwrap(),
        ]),
        None,
        false,
    )
    .unwrap();
    let mut p = plan(&r, &[clip], music.to_str().unwrap(), "cine", "", true).unwrap();
    p.profile = "test".into();
    p.assume_sdr = true;
    p.normalize = true;
    p.clean_dialogue = true;
    (dir, clean, r, p)
}
fn leer_pcm(path: &PathBuf, canales: usize) -> Vec<Vec<f32>> {
    let bytes = fs::read(path).unwrap();
    assert_eq!(bytes.len() % (canales * 4), 0);
    bytes
        .chunks_exact(canales * 4)
        .map(|f| {
            f.chunks_exact(4)
                .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        })
        .collect()
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn premix_nativo_con_inserts_ducking_y_loudnorm_medido() {
    let (dir, _clean, r, p) = fixture("premix");
    // Grafo del usuario: reverb por send a effects + fader de música
    // automatizado; restauración y true-peak de máster los aporta la
    // ruta por defecto.
    let grafo: audio_graph::GrafoConfig = serde_json::from_value(json!({
        "inserts": [{"tipo": "reverb", "bus": "effects", "wet": 0.5, "rt60_s": 0.8}],
        "sends": [{"desde": "dialogue", "hacia": "effects", "ganancia": 0.4, "tap": "post_insert"}],
        "faders": [{"bus": "music", "puntos": [
            {"muestra": 0, "valor": 0.22},
            {"muestra": 192000, "valor": 0.11}]}]
    }))
    .unwrap();
    let out = dir.join("premix.raw");
    let (frames, informe) =
        audio_mix::premix_con_grafo(&p, &out, &dir.join("cache"), &r, 128, &grafo).unwrap();
    assert_eq!(frames, 192_000);
    assert_eq!(fs::metadata(&out).unwrap().len(), frames * 8);
    assert_eq!(informe["provider"], "native_bus_graph_premix");
    assert_eq!(informe["ffmpeg_en_mezcla"], false);
    let inserts = informe["inserts"].as_array().unwrap();
    for esperado in [
        "restauracion@dialogue",
        "reverb@effects",
        "true_peak@master",
    ] {
        assert!(
            inserts.iter().any(|i| i == esperado),
            "falta insert {esperado} en {inserts:?}"
        );
    }
    assert_eq!(informe["latency_samples"], 216, "PDC del limitador");
    assert_eq!(informe["latency_compensated"], true);
    let duck = informe["ducking"]["max_music_reduction_db"]
        .as_f64()
        .unwrap();
    assert!(duck > 1.0, "ducking medido {duck} dB");
    assert_eq!(informe["status"], "applied");
    let lufs = informe["output_lufs"].as_f64().unwrap();
    let tp = informe["output_true_peak_dbtp"].as_f64().unwrap();
    assert!(
        (lufs + 16.0).abs() <= 1.0 || informe["true_peak_capped"] == true,
        "LUFS de salida {lufs}"
    );
    assert!(tp <= -1.4, "true-peak de salida {tp} dBTP");
    let x = leer_pcm(&out, 2);
    assert!(x.iter().flatten().all(|v| v.is_finite() && v.abs() <= 1.0));
    assert!(x.iter().flatten().any(|v| v.abs() > 0.01));
    println!("PREMIX_NATIVO_E2E {}", informe);
}

#[test]
#[ignore = "requires FFmpeg and ffprobe"]
fn secuencia_51_buses_pdc_automatizacion_qc_y_export_multicanal() {
    let (dir, _clean, r, p) = fixture("secuencia");
    let original = dir.join("original.json");
    save_new(&original, &p).unwrap();
    let v2 = dir.join("v2.json");
    migration::migrate(&original, &v2).unwrap();
    let j = dir.join("journal");
    commands::init(&v2, &j).unwrap();

    let mix: sequence_audio::Mix = serde_json::from_value(json!({
        "master_layout": "5.1",
        "grafo": {
            "inserts": [
                {"tipo": "restauracion", "bus": "dialogue"},
                {"tipo": "reverb", "bus": "music", "wet": 0.3, "rt60_s": 0.8},
                {"tipo": "true_peak", "bus": "master", "ceiling_dbtp": -1.5}
            ],
            "sends": [{"desde": "dialogue", "hacia": "effects", "ganancia": 0.25, "tap": "post_insert"}],
            "faders": [{"bus": "music", "puntos": [
                {"muestra": 0, "valor": 0.22},
                {"muestra": 96000, "valor": 0.11},
                {"muestra": 192000, "valor": 0.22}]}],
            "master": [{"muestra": 0, "valor": 1.0}, {"muestra": 192000, "valor": 0.9}]
        }
    }))
    .unwrap();
    assert!(mix.es_51());
    let cache = dir.join("cache");
    let blocks = dir.join("blocks");
    let full = dir.join("full51.raw");
    let report =
        sequence_audio::render_cached(&j, &full, &cache, 0, 192_000, &mix, &r, 128, &blocks, 4)
            .unwrap();
    assert_eq!(report["master_layout"], "5.1");
    assert_eq!(report["channels"], 6);
    assert_eq!(report["mix"]["channels"], 6);
    assert_eq!(fs::metadata(&full).unwrap().len(), 192_000 * 24);
    let grafo = &report["mix"]["grafo"];
    assert_eq!(grafo["master_layout"], "5.1");
    assert_eq!(
        grafo["latency_samples"], 216,
        "PDC total con limitador de máster"
    );
    let buses = grafo["buses"].as_array().unwrap();
    let destino = |id: &str| {
        buses
            .iter()
            .find(|b| b["id"] == id)
            .map(|b| b["destino_51"].as_str().unwrap_or("").to_string())
    };
    assert_eq!(destino("dialogue").as_deref(), Some("centro"));
    assert_eq!(destino("music").as_deref(), Some("lr_surround"));
    assert_eq!(destino("effects").as_deref(), Some("lr_surround"));
    // QC medido sobre el PCM entregado, canal a canal.
    let qc = &report["mix"]["qc"];
    assert_eq!(qc["layout"], "5.1");
    let canales = qc["canales"].as_array().unwrap();
    assert_eq!(canales.len(), 6);
    for (i, nombre) in ["L", "R", "C", "LFE", "Ls", "Rs"].iter().enumerate() {
        assert_eq!(canales[i]["nombre"], *nombre);
        let peak = canales[i]["peak"].as_f64().unwrap();
        assert!(peak > 0.005, "canal {nombre} sin señal: pico {peak}");
    }
    let tp = qc["true_peak_dbtp"].as_f64().unwrap();
    assert!(tp <= -1.4, "true-peak 5.1 {tp} dBTP sobre el techo -1,5");
    assert!(qc["integrated_lufs"].as_f64().is_some(), "LUFS 5.1 medido");
    // Diálogo en el centro: C domina sobre L en energía de voz.
    let x = leer_pcm(&full, 6);
    let energia = |ch: usize| x.iter().map(|f| (f[ch] as f64).powi(2)).sum::<f64>();
    assert!(energia(2) > energia(0), "el diálogo debe vivir en C");
    assert!(energia(4) > 0.0 && energia(5) > 0.0, "surrounds con señal");

    // Continuidad DSP: rango tardío = sufijo bit a bit (prefijo
    // procesado desde 0, inserts y cruce LFE incluidos).
    let rango = dir.join("rango51.raw");
    sequence_audio::render_cached(
        &j, &rango, &cache, 96_000, 96_000, &mix, &r, 128, &blocks, 4,
    )
    .unwrap();
    let y = leer_pcm(&rango, 6);
    assert_eq!(y.as_slice(), &x[96_000..], "rango 5.1 exacto");

    // WAV 5.1 extensible verificado por ffprobe.
    let wav = dir.join("secuencia51.wav");
    let wr = sequence_audio::render_wav(&j, &wav, &cache, 0, 192_000, &mix, &r, 128, &blocks, 4)
        .unwrap();
    assert_eq!(wr["container"], "wav_ieee_float32_5.1_side_extensible");
    let wi = r.probe(&wav, false).unwrap();
    let ws = &wi["streams"][0];
    assert_eq!(ws["codec_name"], "pcm_f32le");
    assert_eq!(ws["channels"], 6);
    assert!(
        ws["channel_layout"].as_str().unwrap_or("").contains("5.1"),
        "layout WAV {}",
        ws["channel_layout"]
    );

    // MP4 con AAC 5.1 verificado en el informe de entrega.
    let mp4 = dir.join("secuencia51.mp4");
    let mr = sequence::render_mixed(&j, &mp4, &cache, &r, 128, &mix, &blocks, 4).unwrap();
    assert_eq!(mr["audio_channels"], 6);
    assert!(
        mr["audio_layout"].as_str().unwrap_or("").contains("5.1"),
        "layout MP4 {}",
        mr["audio_layout"]
    );
    assert_eq!(mr["master_pcm_sha256"], report["output_sha256"]);
    println!(
        "SECUENCIA_51_E2E qc={} mp4_layout={}",
        qc, mr["audio_layout"]
    );
}
