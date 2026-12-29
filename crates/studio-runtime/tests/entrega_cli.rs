//! Cuarta ola: comando CLI propio de la entrega con preset
//! (`corrientes-exportar`), paso 5 del flujo guiado. Ayuda en español,
//! abstención previa con motivos sin crear archivo y E2E sintético por
//! CLI con material generado en la prueba (FFmpeg, `#[ignore]` como los
//! vecinos). Quinta ola: con «-» muxea la pista de subtítulos del
//! documento y acepta el WAV de `primitivas-limpieza-escribir`.
//! Sin IA: señal y aritmética.
use douno_studio::{commands, migration, primitivas};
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
    fn nuevo(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-entrega-cli-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    /// Journal del demo (160×90, con títulos): sirve para la abstención.
    fn demo(tag: &str) -> Self {
        let f = Self::nuevo(tag);
        let demo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demo");
        for name in [
            "red.mp4",
            "blue.mp4",
            "green.mp4",
            "music.wav",
            "production.studio.json",
        ] {
            fs::copy(demo.join(name), f.0.join(name)).unwrap();
        }
        migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2.json")).unwrap();
        commands::init(&f.0.join("v2.json"), &f.journal()).unwrap();
        f
    }
    fn journal(&self) -> PathBuf {
        self.0.join("journal")
    }
}

fn cli(args: &[&std::ffi::OsStr]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn cli_exportar_ayuda_en_espanol_y_presets() {
    let out = cli(&["corrientes-exportar".as_ref(), "--help".as_ref()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ayuda = String::from_utf8_lossy(&out.stdout);
    for esperado in [
        "corrientes-exportar",
        "exportar el montaje",
        "abstención con motivo",
        "QC",
        "horizontal-1080p30",
        "OPCIONES_JSON",
        "sequence-render",
    ] {
        assert!(ayuda.contains(esperado), "ayuda sin «{esperado}»:\n{ayuda}");
    }
    // La ayuda general también nombra el comando.
    let out = cli(&["--help".as_ref()]);
    assert!(out.status.success());
    let general = String::from_utf8_lossy(&out.stdout);
    assert!(
        general.contains("corrientes-exportar JOURNAL PRESET_ID"),
        "{general}"
    );
    // Catálogo de presets legible por máquina.
    let out = cli(&["corrientes-exportar".as_ref(), "--presets".as_ref()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let catalogo: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let presets = catalogo["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 12, "{catalogo}");
    let h = presets
        .iter()
        .find(|p| p["id"] == "horizontal-1080p30")
        .unwrap();
    assert_eq!(h["geometria"], serde_json::json!([1920, 1080]));
    assert_eq!(h["lufs_objetivo"], -14.0);
    assert_eq!(h["digest"].as_str().unwrap().len(), 64);
    let v720 = presets
        .iter()
        .find(|p| p["id"] == "vertical-720x1280-30")
        .unwrap();
    assert_eq!(v720["geometria"], serde_json::json!([720, 1280]));
    assert_eq!(v720["upscale_max"], 1.0, "sin upscale: no inventa píxeles");
}

#[test]
fn cli_exportar_abstencion_previa_sin_archivo() {
    let f = Fixture::demo("abstencion");
    let salida = f.0.join("entrega.mp4");
    // Sin audio limpio ni subtítulos («-») y con los títulos del demo:
    // abstención completa con motivos, JSON legible, error y sin archivo.
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        "-".as_ref(),
        "-".as_ref(),
        salida.as_os_str(),
    ]);
    assert!(!out.status.success(), "la abstención sale con error");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("abstención:"), "{stderr}");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["estado"], "abstencion", "{v}");
    assert_eq!(v["publicado"], false);
    assert!(v["plan"].is_null() && v["qc"].is_null());
    let motivos: Vec<&str> = v["motivos_abstencion"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m.as_str())
        .collect();
    for esperado in ["audio limpio", "subtítulos", "título"] {
        assert!(
            motivos.iter().any(|m| m.contains(esperado)),
            "motivos sin «{esperado}»: {motivos:?}"
        );
    }
    assert!(!salida.exists(), "la abstención no crea archivo");
    assert_eq!(commands::status(&f.journal()).unwrap().revision, 0);

    // Preset desconocido: error en español con el catálogo, sin archivo.
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "diagonal-999".as_ref(),
        "-".as_ref(),
        "-".as_ref(),
        salida.as_os_str(),
    ]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("desconocido") && stderr.contains("horizontal-1080p30"),
        "{stderr}"
    );
    assert!(!salida.exists());
}

/// E2E sintético por CLI: material 1920×1080 generado con FFmpeg en la
/// prueba, journal real (migración + init), audio limpio y subtítulos
/// generados, preset del catálogo con draft. Publica solo con QC en
/// verde; el upscale a 4K se abstiene sin archivo y la salida existente
/// no se sobrescribe. Requiere ffmpeg/ffprobe: `#[ignore]` como vecinos.
#[test]
#[ignore]
fn cli_exportar_e2e_sintetico_publica_con_qc() {
    let f = Fixture::nuevo("e2e");
    let ffmpeg = |args: &[String]| {
        let mut cmd = douno_media_io::ffmpeg();
        cmd.args(args);
        douno_media_io::checked_timeout(&mut cmd, std::time::Duration::from_secs(300))
            .unwrap_or_else(|e| panic!("ffmpeg {args:?}: {e}"));
    };
    let s = |v: &str| v.to_string();
    // Material propio: 3 s 1920×1080@30 con tono; música y audio limpio
    // (ráfagas de seno con pausas, medible en loudness).
    let material = f.0.join("material.mp4");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("testsrc2=size=1920x1080:rate=30:duration=3"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=330:sample_rate=48000:duration=3"),
        s("-map"),
        s("0:v"),
        s("-map"),
        s("1:a"),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("ultrafast"),
        s("-crf"),
        s("20"),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        s("128k"),
        material.to_string_lossy().into_owned(),
    ]);
    let musica = f.0.join("music.wav");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=220:sample_rate=48000:duration=3"),
        s("-ac"),
        s("2"),
        s("-c:a"),
        s("pcm_s16le"),
        musica.to_string_lossy().into_owned(),
    ]);
    let audio_limpio = f.0.join("audio-limpio.wav");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=440:sample_rate=48000:duration=3"),
        s("-af"),
        s(
            "volume=0.25:enable='lt(mod(t\\,1.5)\\,1)',volume=0:enable='gte(mod(t\\,1.5)\\,1)',aformat=channel_layouts=stereo",
        ),
        s("-c:a"),
        s("pcm_s16le"),
        audio_limpio.to_string_lossy().into_owned(),
    ]);
    let subtitulos = f.0.join("subtitulos.srt");
    fs::write(
        &subtitulos,
        "1\n00:00:00,100 --> 00:00:00,900\nPrimera frase sintética.\n\n\
         2\n00:00:01,600 --> 00:00:02,400\nSegunda frase sintética.\n",
    )
    .unwrap();

    // Proyecto v1 16:9 de un plano y journal real sobre él.
    let proyecto = serde_json::json!({
        "schema": 1, "profile": "16:9", "tone": "cine",
        "music": "music.wav", "font": "", "look": "neutral", "fit": "contain",
        "music_gain": 0.22, "normalize": true, "clean_dialogue": true,
        "shots": [{
            "path": "material.mp4", "available": 90, "has_audio": true,
            "sha256": douno_media_io::hash(&material).unwrap(),
            "id": "plano-e2e", "start": 0, "frames": 90, "locked": false,
            "dialogue": false, "title": "", "template": "none",
            "reason": "material sintético E2E CLI",
        }],
    });
    fs::write(
        f.0.join("production.studio.json"),
        serde_json::to_vec_pretty(&proyecto).unwrap(),
    )
    .unwrap();
    migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2.json")).unwrap();
    commands::init(&f.0.join("v2.json"), &f.journal()).unwrap();

    let opciones = f.0.join("opciones.json");
    fs::write(&opciones, br#"{"draft": true}"#).unwrap();
    let salida = f.0.join("entrega.mp4");
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        audio_limpio.as_os_str(),
        subtitulos.as_os_str(),
        salida.as_os_str(),
        opciones.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    println!("E2E CLI: {}", serde_json::to_string_pretty(&v).unwrap());
    assert_eq!(v["estado"], "publicado", "{v}");
    assert_eq!(v["publicado"], true);
    assert!(salida.is_file() && fs::metadata(&salida).unwrap().len() > 0);
    assert_eq!(v["qc"]["pasa"], true, "{}", v["qc"]["resumen"]);
    assert!(
        v["qc"]["chequeos"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["pasa"] == true),
        "{v}"
    );
    let medida = &v["salida_medida"];
    assert_eq!(medida["ancho"], 1920);
    assert_eq!(medida["alto"], 1080);
    assert_eq!(medida["fps"], serde_json::json!([30, 1]));
    assert_eq!(medida["subtitulos_presentes"], true);
    let lufs = medida["lufs_integrado"].as_f64().unwrap();
    let tp = medida["true_peak_dbtp"].as_f64().unwrap();
    assert!(
        (lufs + 14.0).abs() <= 1.0,
        "LUFS medido {lufs} fuera de tolerancia del preset"
    );
    assert!(
        tp <= -1.0,
        "true-peak medido {tp} sobre el techo del preset"
    );
    assert!((medida["duracion_s"].as_f64().unwrap() - 3.0).abs() <= 1.0 / 30.0 + 0.01);
    println!(
        "mediciones QC E2E CLI: LUFS {lufs:.2} (objetivo -14±1), TP {tp:.2} dBTP (techo -1), ganancia {:+.2} dB, escala {:.2}",
        v["plan"]["ganancia_db"].as_f64().unwrap(),
        v["plan"]["escala"].as_f64().unwrap()
    );

    // No sobrescribe la salida publicada.
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        audio_limpio.as_os_str(),
        subtitulos.as_os_str(),
        salida.as_os_str(),
        opciones.as_os_str(),
    ]);
    assert!(!out.status.success(), "salida existente no se sobrescribe");

    // Upscale a 4K desde 1080p: abstención con motivo y sin archivo.
    let salida_4k = f.0.join("entrega-4k.mp4");
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-4k30".as_ref(),
        audio_limpio.as_os_str(),
        subtitulos.as_os_str(),
        salida_4k.as_os_str(),
        opciones.as_os_str(),
    ]);
    assert!(!out.status.success(), "la abstención sale con error");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["estado"], "abstencion", "{v}");
    assert!(
        v["motivos_abstencion"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m.as_str().unwrap().contains("upscale")),
        "{v}"
    );
    assert!(!salida_4k.exists(), "la abstención no crea archivo");
}

/// Importa un SRT como pista del documento por preview+commit con
/// digest (la puerta aprobada de la cuarta ola).
fn importar_pista(f: &Fixture, srt: &str) {
    let op = primitivas::op_importar_subtitulos(srt, Some("srt")).unwrap();
    let preview = primitivas::preview(&f.journal(), &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    primitivas::commit(&f.journal(), op, &approval).unwrap();
}

const SRT_PISTA: &str = "1\n00:00:00,500 --> 00:00:02,500\nPrimera frase de la pista.\n\n\
                         2\n00:00:03,000 --> 00:00:05,000\nSegunda frase de la pista.\n";

/// Con pista en el documento y «-» ya no hay motivo «sin subtítulos»:
/// la pista se muxearía (origen+digest declarados en notas y JSON) y la
/// abstención restante es solo la del resto del journal. Un archivo
/// externo explícito manda sobre la pista, declarado. Sin pista ni
/// archivo la abstención queda intacta (prueba de abstención previa).
#[test]
fn cli_exportar_pista_del_documento_se_declara_y_manda_el_externo() {
    let f = Fixture::demo("pista");
    importar_pista(&f, SRT_PISTA);
    let view = commands::view(&f.journal()).unwrap();
    let guardada = primitivas::pista_subtitulos(&view.document)
        .unwrap()
        .unwrap();
    assert_eq!(guardada.pista.cues.len(), 2);
    let salida = f.0.join("entrega.mp4");

    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        "-".as_ref(),
        "-".as_ref(),
        salida.as_os_str(),
    ]);
    assert!(!out.status.success(), "sigue absteniéndose por lo demás");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["estado"], "abstencion", "{v}");
    let motivos: Vec<&str> = v["motivos_abstencion"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m.as_str())
        .collect();
    assert!(
        !motivos.iter().any(|m| m.contains("sin subtítulos")),
        "la pista cubre los subtítulos: {motivos:?}"
    );
    assert!(
        !motivos.iter().any(|m| m.contains("subtitle_track")),
        "el registro de la pista es procedencia, no pérdida: {motivos:?}"
    );
    assert_eq!(v["subtitulos"]["origen"], "pista_documento", "{v}");
    assert_eq!(v["subtitulos"]["registro"], guardada.origen.as_str());
    assert_eq!(v["subtitulos"]["digest"], guardada.digest.as_str());
    assert_eq!(v["subtitulos"]["cues"], 2);
    assert_eq!(v["subtitulos"]["precision_contenedor_ms"], 1);
    assert_eq!(v["subtitulos"]["srt_sha256"].as_str().unwrap().len(), 64);
    let notas: Vec<&str> = v["notas"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n.as_str())
        .collect();
    assert!(
        notas.iter().any(|n| n.contains("_edit_subtitulos_v1")
            && n.contains(&guardada.origen)
            && n.contains(&guardada.digest)),
        "notas sin origen+digest de la pista: {notas:?}"
    );
    assert!(!salida.exists(), "la abstención no crea archivo");

    // Archivo externo explícito: manda sobre la pista, declarado.
    let externos = f.0.join("externos.srt");
    fs::write(&externos, SRT_PISTA).unwrap();
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        "-".as_ref(),
        externos.as_os_str(),
        salida.as_os_str(),
    ]);
    assert!(!out.status.success());
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["subtitulos"]["origen"], "archivo_externo", "{v}");
    assert_eq!(
        v["subtitulos"]["pista_documento_no_muxada"]["digest"],
        guardada.digest.as_str()
    );
    let notas: Vec<&str> = v["notas"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n.as_str())
        .collect();
    assert!(
        notas.iter().any(|n| n.contains("mandan sobre la pista")),
        "{notas:?}"
    );
    assert!(!salida.exists());
}

/// E2E quinta ola: el WAV que produce `primitivas-limpieza-escribir`
/// desde material sucio es el audio limpio que `corrientes-exportar`
/// acepta, y con «-» en subtítulos muxea la pista del documento como
/// mov_text. Reimportado el archivo producido, los cues extraídos
/// coinciden con la pista (texto exacto, tiempos a la precisión de
/// 1 ms del contenedor). Requiere ffmpeg/ffprobe: `#[ignore]`.
#[test]
#[ignore]
fn cli_exportar_e2e_pista_documento_y_audio_limpio_producido() {
    let f = Fixture::nuevo("e2e-pista");
    let ffmpeg = |args: &[String]| {
        let mut cmd = douno_media_io::ffmpeg();
        cmd.args(args);
        douno_media_io::checked_timeout(&mut cmd, std::time::Duration::from_secs(300))
            .unwrap_or_else(|e| panic!("ffmpeg {args:?}: {e}"));
    };
    let s = |v: &str| v.to_string();
    let material = f.0.join("material.mp4");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("testsrc2=size=1920x1080:rate=30:duration=3"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=330:sample_rate=48000:duration=3"),
        s("-map"),
        s("0:v"),
        s("-map"),
        s("1:a"),
        s("-c:v"),
        s("libx264"),
        s("-preset"),
        s("ultrafast"),
        s("-crf"),
        s("20"),
        s("-c:a"),
        s("aac"),
        s("-b:a"),
        s("128k"),
        material.to_string_lossy().into_owned(),
    ]);
    let musica = f.0.join("music.wav");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=220:sample_rate=48000:duration=3"),
        s("-ac"),
        s("2"),
        s("-c:a"),
        s("pcm_s16le"),
        musica.to_string_lossy().into_owned(),
    ]);

    // Sucio con verdad conocida (ráfagas 440 Hz + hum 50 Hz + clicks +
    // ruido LCG + DC) y perfil de solo ruido: el productor de la
    // quinta ola escribe el audio limpio que la entrega exige.
    let ruido_lcg = |n: usize, semilla: u32| -> Vec<f32> {
        let mut estado = semilla;
        (0..n)
            .map(|_| {
                estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((estado >> 9) as f32 / (1u32 << 22) as f32 - 1.0) * 0.02
            })
            .collect()
    };
    let n = 3 * 48_000;
    let nz = ruido_lcg(n, 7);
    let sucio: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let voz = if t % 1.5 < 1.0 {
                0.30 * (2.0 * std::f64::consts::PI * 440.0 * t).sin()
            } else {
                0.0
            };
            let hum = 0.05 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            let click = if i % 17_760 == 8_880 { 0.6 } else { 0.0 };
            let v = (voz + hum + click + 0.01) as f32 + nz[i];
            [v, v]
        })
        .collect();
    let nz = ruido_lcg(48_000, 11);
    let perfil: Vec<[f32; 2]> = (0..48_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let hum = 0.05 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            let v = (hum + 0.01) as f32 + nz[i];
            [v, v]
        })
        .collect();
    let escribir_pcm = |path: &Path, x: &[[f32; 2]]| {
        let bytes: Vec<u8> = x
            .iter()
            .flat_map(|fr| fr.iter().flat_map(|v| v.to_le_bytes()))
            .collect();
        fs::write(path, bytes).unwrap();
    };
    let sucio_path = f.0.join("sucio.f32le");
    let perfil_path = f.0.join("ruido.f32le");
    escribir_pcm(&sucio_path, &sucio);
    escribir_pcm(&perfil_path, &perfil);
    let audio_limpio = f.0.join("audio-limpio.wav");
    let out = cli(&[
        "primitivas-limpieza-escribir".as_ref(),
        sucio_path.as_os_str(),
        perfil_path.as_os_str(),
        audio_limpio.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "limpieza-escribir: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["estado"], "escrito", "{v}");
    assert_eq!(
        v["sha256"].as_str().unwrap(),
        douno_media_io::hash(&audio_limpio).unwrap()
    );

    // Journal real de un plano + pista de subtítulos aprobada.
    let proyecto = serde_json::json!({
        "schema": 1, "profile": "16:9", "tone": "cine",
        "music": "music.wav", "font": "", "look": "neutral", "fit": "contain",
        "music_gain": 0.22, "normalize": true, "clean_dialogue": true,
        "shots": [{
            "path": "material.mp4", "available": 90, "has_audio": true,
            "sha256": douno_media_io::hash(&material).unwrap(),
            "id": "plano-e2e-pista", "start": 0, "frames": 90, "locked": false,
            "dialogue": false, "title": "", "template": "none",
            "reason": "material sintético E2E pista",
        }],
    });
    fs::write(
        f.0.join("production.studio.json"),
        serde_json::to_vec_pretty(&proyecto).unwrap(),
    )
    .unwrap();
    migration::migrate(&f.0.join("production.studio.json"), &f.0.join("v2.json")).unwrap();
    commands::init(&f.0.join("v2.json"), &f.journal()).unwrap();
    importar_pista(
        &f,
        "1\n00:00:00,100 --> 00:00:00,900\nPrimera frase de la pista.\n\n\
         2\n00:00:01,600 --> 00:00:02,400\nSegunda frase de la pista.\n",
    );
    let view = commands::view(&f.journal()).unwrap();
    let guardada = primitivas::pista_subtitulos(&view.document)
        .unwrap()
        .unwrap();

    // Exportar con «-» en subtítulos: muxea la pista del documento.
    let opciones = f.0.join("opciones.json");
    fs::write(&opciones, br#"{"draft": true}"#).unwrap();
    let salida = f.0.join("entrega.mp4");
    let out = cli(&[
        "corrientes-exportar".as_ref(),
        f.journal().as_os_str(),
        "horizontal-1080p30".as_ref(),
        audio_limpio.as_os_str(),
        "-".as_ref(),
        salida.as_os_str(),
        opciones.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    println!("E2E pista: {}", serde_json::to_string_pretty(&v).unwrap());
    assert_eq!(v["estado"], "publicado", "{v}");
    assert_eq!(v["qc"]["pasa"], true, "{}", v["qc"]["resumen"]);
    assert_eq!(v["subtitulos"]["origen"], "pista_documento", "{v}");
    assert_eq!(v["subtitulos"]["digest"], guardada.digest.as_str());
    assert_eq!(v["salida_medida"]["subtitulos_presentes"], true);
    let lufs = v["salida_medida"]["lufs_integrado"].as_f64().unwrap();
    let tp = v["salida_medida"]["true_peak_dbtp"].as_f64().unwrap();
    assert!((lufs + 14.0).abs() <= 1.0, "LUFS {lufs} fuera del preset");
    assert!(tp <= -1.0, "TP {tp} sobre el techo del preset");

    // Reimportar lo producido: la pista es mov_text y sus cues coinciden
    // con la pista del documento (texto exacto, tiempos ±1 ms).
    let probe = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "s",
            "-show_entries",
            "stream=codec_name",
            "-of",
            "csv=p=0",
        ])
        .arg(&salida)
        .output()
        .unwrap();
    assert!(probe.status.success());
    assert_eq!(String::from_utf8_lossy(&probe.stdout).trim(), "mov_text");
    let extraidos = f.0.join("extraidos.srt");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-i"),
        salida.to_string_lossy().into_owned(),
        s("-map"),
        s("0:s:0"),
        s("-c:s"),
        s("srt"),
        extraidos.to_string_lossy().into_owned(),
    ]);
    let texto = fs::read_to_string(&extraidos).unwrap();
    let vuelta = primitivas::importar_a_pista(&texto, Some("srt")).unwrap();
    assert_eq!(vuelta.cues.len(), guardada.pista.cues.len(), "{texto}");
    for (esperado, medido) in guardada.pista.cues.iter().zip(&vuelta.cues) {
        assert!(
            esperado.inicio.abs_diff(medido.inicio) <= 48,
            "inicio {} vs {} (precisión 1 ms = 48 muestras)",
            esperado.inicio,
            medido.inicio
        );
        assert!(
            esperado.fin.abs_diff(medido.fin) <= 48,
            "fin {} vs {}",
            esperado.fin,
            medido.fin
        );
        let texto_esperado: Vec<String> = esperado
            .lineas
            .iter()
            .map(|l| l.iter().map(|t| t.texto.as_str()).collect())
            .collect();
        let texto_medido: Vec<String> = medido
            .lineas
            .iter()
            .map(|l| l.iter().map(|t| t.texto.trim()).collect::<String>())
            .collect();
        assert_eq!(texto_medido, texto_esperado);
    }
    println!(
        "mediciones E2E pista: LUFS {lufs:.2}, TP {tp:.2} dBTP, {} cues mov_text reimportados exactos a 1 ms",
        vuelta.cues.len()
    );
}
