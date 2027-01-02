//! Quinta ola, paquete 2: productor de audio limpio
//! (`primitivas-limpieza-escribir`). La misma cadena del preview escribe
//! el WAV que `corrientes-exportar` exige, con digest y mediciones
//! antes/después; entrada no medible es abstención con motivos y sin
//! archivo. Sintético sucio con verdad conocida (ráfagas 440 Hz + hum
//! 50 Hz + clicks + ruido + DC), reimportado y remedido. Sin IA.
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
    fn nuevo(tag: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "studio-limpieza-escribir-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}

fn cli(args: &[&std::ffi::OsStr]) -> std::process::Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio"))
        .args(args)
        .output()
        .unwrap()
}

/// Ruido determinista (LCG) en [-amp, amp], misma semilla siempre.
fn ruido(n: usize, amp: f32, semilla: u32) -> Vec<f32> {
    let mut estado = semilla;
    (0..n)
        .map(|_| {
            estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let u = (estado >> 9) as f32 / (1u32 << 22) as f32 - 1.0;
            u * amp
        })
        .collect()
}

fn escribir_pcm(path: &PathBuf, x: &[[f32; 2]]) {
    let bytes: Vec<u8> = x
        .iter()
        .flat_map(|f| f.iter().flat_map(|v| v.to_le_bytes()))
        .collect();
    fs::write(path, bytes).unwrap();
}

/// Sucio con verdad conocida: 3 s de ráfagas 440 Hz (1 s sí, 0,5 s no)
/// a 0,30 + hum 50 Hz a 0,05 + clicks de +0,6 cada 0,37 s + ruido a
/// 0,02 + DC 0,01. Perfil: 1 s de solo hum + ruido + DC.
fn sucio_y_perfil() -> (Vec<[f32; 2]>, Vec<[f32; 2]>) {
    let n = 3 * 48_000;
    let nz = ruido(n, 0.02, 7);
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
    let nz = ruido(48_000, 0.02, 11);
    let perfil: Vec<[f32; 2]> = (0..48_000)
        .map(|i| {
            let t = i as f64 / 48_000.0;
            let hum = 0.05 * (2.0 * std::f64::consts::PI * 50.0 * t).sin();
            let v = (hum + 0.01) as f32 + nz[i];
            [v, v]
        })
        .collect();
    (sucio, perfil)
}

#[test]
fn limpieza_escribir_ayuda_en_espanol() {
    let out = cli(&["primitivas-limpieza-escribir".as_ref(), "--help".as_ref()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ayuda = String::from_utf8_lossy(&out.stdout);
    for esperado in [
        "primitivas-limpieza-escribir",
        "audio limpio",
        "corrientes-exportar",
        "abstención con",
        "nunca sobrescribe",
    ] {
        assert!(ayuda.contains(esperado), "ayuda sin «{esperado}»:\n{ayuda}");
    }
    let out = cli(&["--help".as_ref()]);
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout)
            .contains("primitivas-limpieza-escribir PCM_F32LE"),
        "la ayuda general nombra el comando"
    );
}

#[test]
fn limpieza_escribir_sucio_wav_reimportado_y_remedido() {
    let f = Fixture::nuevo("sucio");
    let (sucio, perfil) = sucio_y_perfil();
    let entrada = f.0.join("sucio.f32le");
    let ruido_path = f.0.join("ruido.f32le");
    escribir_pcm(&entrada, &sucio);
    escribir_pcm(&ruido_path, &perfil);
    let salida = f.0.join("audio-limpio.wav");
    let out = cli(&[
        "primitivas-limpieza-escribir".as_ref(),
        entrada.as_os_str(),
        ruido_path.as_os_str(),
        salida.as_os_str(),
    ]);
    assert!(
        out.status.success(),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    println!("limpieza-escribir: {}", serde_json::to_string_pretty(&v).unwrap());
    assert_eq!(v["estado"], "escrito", "{v}");
    assert_eq!(v["escrito"], true);
    assert!(salida.is_file());

    // Digest declarado = sha256 del archivo producido.
    let sha = v["sha256"].as_str().unwrap();
    assert_eq!(sha.len(), 64);
    assert_eq!(sha, douno_media_io::hash(&salida).unwrap());

    // Formato declarado y cabecera WAV f32le estéreo 48 kHz reales.
    assert_eq!(v["formato"]["codec"], "pcm_f32le");
    assert_eq!(v["formato"]["canales"], 2);
    assert_eq!(v["formato"]["sample_rate"], 48_000);
    assert_eq!(v["formato"]["muestras"], 144_000);
    let bytes = fs::read(&salida).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..16], b"WAVEfmt ");
    assert_eq!(u16::from_le_bytes(bytes[20..22].try_into().unwrap()), 3);
    assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(bytes[24..28].try_into().unwrap()),
        48_000
    );
    assert_eq!(&bytes[48..52], b"data");
    assert_eq!(bytes.len(), 56 + 144_000 * 8);

    // Reimportado y remedido: LUFS/true-peak coinciden con lo declarado
    // en report.after (las muestras viajan exactas en f32).
    let muestras: Vec<[f32; 2]> = bytes[56..]
        .chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect();
    let medido =
        douno_studio::audio_loudness::measure(&muestras, &douno_studio::Runner::default())
            .unwrap();
    let lufs = medido.integrated_lufs.unwrap();
    let tp = medido.true_peak_dbtp.unwrap();
    let lufs_declarado = v["report"]["after"]["integrated_lufs"].as_f64().unwrap();
    let tp_declarado = v["report"]["after"]["true_peak_dbtp"].as_f64().unwrap();
    assert!(
        (lufs - lufs_declarado).abs() <= 0.05,
        "LUFS remedido {lufs} vs declarado {lufs_declarado}"
    );
    assert!(
        (tp - tp_declarado).abs() <= 0.05,
        "TP remedido {tp} vs declarado {tp_declarado}"
    );
    assert!(tp <= -1.5 + 0.05, "techo de la cadena: TP {tp}");

    // Cadena aplicada y mediciones con verdad conocida: de-click repara
    // los clicks sembrados, el hum de 50 Hz cae, el DC casi desaparece.
    let cadena: Vec<&str> = v["cadena"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.as_str())
        .collect();
    for etapa in ["declick", "dehum_auto_50hz_x4", "normalize_lufs_true_peak"] {
        assert!(cadena.contains(&etapa), "cadena sin {etapa}: {cadena:?}");
    }
    assert!(
        cadena.iter().any(|s| s.starts_with("spectral_noise_reduction")),
        "{cadena:?}"
    );
    let reparadas = v["report"]["declick"]["repaired_runs"].as_u64().unwrap();
    assert!(reparadas >= 4, "clicks sembrados reparados: {reparadas}");
    let hum_antes = v["hum"]["antes_dbfs"].as_f64().unwrap();
    let hum_despues = v["hum"]["despues_dbfs"].as_f64().unwrap();
    assert_eq!(v["hum"]["frecuencia_red_hz"], 50.0);
    assert!(
        hum_despues < hum_antes - 6.0,
        "hum 50 Hz: {hum_antes:.1} -> {hum_despues:.1} dBFS"
    );
    let dc_antes = v["report"]["before"]["left_dc"].as_f64().unwrap().abs();
    let dc_despues = v["report"]["after"]["left_dc"].as_f64().unwrap().abs();
    assert!(
        dc_despues < dc_antes / 4.0,
        "DC: {dc_antes} -> {dc_despues}"
    );
    println!(
        "mediciones limpieza: LUFS {:.2} -> {:.2}, TP {:.2} -> {:.2} dBTP, hum {:.1} -> {:.1} dBFS, de-click {} rachas, DC {:.5} -> {:.5}",
        v["report"]["before"]["integrated_lufs"].as_f64().unwrap(),
        lufs,
        v["report"]["before"]["true_peak_dbtp"].as_f64().unwrap(),
        tp,
        hum_antes,
        hum_despues,
        reparadas,
        dc_antes,
        dc_despues
    );

    // Nunca sobrescribe la salida producida.
    let out = cli(&[
        "primitivas-limpieza-escribir".as_ref(),
        entrada.as_os_str(),
        ruido_path.as_os_str(),
        salida.as_os_str(),
    ]);
    assert!(!out.status.success(), "salida existente no se sobrescribe");
    assert_eq!(douno_media_io::hash(&salida).unwrap(), sha);
}

#[test]
fn limpieza_escribir_abstenciones_sin_archivo() {
    let f = Fixture::nuevo("abstenciones");
    let (sucio, perfil) = sucio_y_perfil();
    let entrada = f.0.join("sucio.f32le");
    let ruido_path = f.0.join("ruido.f32le");
    escribir_pcm(&entrada, &sucio);
    escribir_pcm(&ruido_path, &perfil);

    let casos: Vec<(&str, PathBuf, String, &str)> = {
        let vacia = f.0.join("vacia.f32le");
        fs::write(&vacia, b"").unwrap();
        let mut con_nan = sucio.clone();
        con_nan[1_000] = [f32::NAN, 0.0];
        let nan = f.0.join("nan.f32le");
        escribir_pcm(&nan, &con_nan);
        let silencio = f.0.join("silencio.f32le");
        escribir_pcm(&silencio, &vec![[0.0; 2]; 48_000]);
        let perfil_silencio = f.0.join("perfil-silencio.f32le");
        escribir_pcm(&perfil_silencio, &vec![[0.0; 2]; 48_000]);
        let larga = f.0.join("larga.f32le");
        escribir_pcm(&larga, &vec![[0.1; 2]; 31 * 48_000]);
        vec![
            ("vacia", vacia, ruido_path.to_str().unwrap().to_string(), "vacío"),
            ("nan", nan, ruido_path.to_str().unwrap().to_string(), "NaN"),
            (
                "silencio",
                silencio,
                ruido_path.to_str().unwrap().to_string(),
                "sin medición LUFS",
            ),
            ("sin-perfil", entrada.clone(), "-".to_string(), "perfil de solo ruido"),
            (
                "perfil-silencio",
                entrada.clone(),
                perfil_silencio.to_str().unwrap().to_string(),
                "silencio total",
            ),
            ("larga", larga, ruido_path.to_str().unwrap().to_string(), "30 s"),
        ]
    };
    for (tag, pcm, ruido_arg, esperado) in casos {
        let salida = f.0.join(format!("salida-{tag}.wav"));
        let out = cli(&[
            "primitivas-limpieza-escribir".as_ref(),
            pcm.as_os_str(),
            ruido_arg.as_str().as_ref(),
            salida.as_os_str(),
        ]);
        assert!(!out.status.success(), "{tag}: la abstención sale con error");
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(v["estado"], "abstencion", "{tag}: {v}");
        assert_eq!(v["escrito"], false, "{tag}");
        assert!(v["sha256"].is_null(), "{tag}");
        let motivos: Vec<&str> = v["motivos_abstencion"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m.as_str())
            .collect();
        assert!(
            motivos.iter().any(|m| m.contains(esperado)),
            "{tag}: motivos sin «{esperado}»: {motivos:?}"
        );
        assert!(!salida.exists(), "{tag}: la abstención no crea archivo");
    }
}
