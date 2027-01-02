//! Fase3 frente B: cola nativa con cancelación intra-trabajo y
//! progreso en cuadros, mezcla 5.1 de buses real (surround/
//! centro/lfe por fuente/bus, monitor, MP4 máster 5.1) y VFR
//! racional exacto (máster con sidecar, preview = export).
//! Material sintético medido, sin material de Mau.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, OutputProfile, ParamValue, Project, Rational, SCHEMA, Track,
    TrackKind,
};
use douno_export::{
    consumir_params, cuadro_preview_en_muestra, cuadro_vfr_en_muestra,
    entregar_cola_desde_params_con_control, entregar_desde_params, monitor_51_a_estereo,
    niveles_canales_db, EstadoTrabajo, ProgresoCola, TrabajoColaParams,
};
use douno_media_io::native::{self, Pcm};

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "edit-fase3-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wav_seno(path: &Path, amp: i16, muestras: usize) {
    let mut buf = Cursor::new(Vec::new());
    let data: Vec<i16> = (0..muestras)
        .flat_map(|i| {
            let v = (f64::from(amp) * (i as f64 * 0.13).sin()) as i16;
            [v, v]
        })
        .collect();
    native::write_wav(&mut buf, &Pcm { channels: 2, data }, muestras).unwrap();
    std::fs::write(path, buf.into_inner()).unwrap();
}

/// 64x36@30, 60 cuadros (2 s), música + voz en pista de audio.
fn proyecto(dir: &Path, params: BTreeMap<String, ParamValue>) -> Project {
    let (w, h, frames) = (64usize, 36usize, 60usize);
    let mut bytes = format!("YUV4MPEG2 W{w} H{h} F30:1 Ip A1:1 C420jpeg\n").into_bytes();
    for i in 0..frames {
        bytes.extend(b"FRAME\n");
        bytes.extend(vec![60 + i as u8; w * h]);
        bytes.extend(vec![128u8; w * h / 2]);
    }
    let video = dir.join("clip.y4m");
    std::fs::write(&video, bytes).unwrap();
    let music = dir.join("musica.wav");
    wav_seno(&music, 3000, 96_000);
    let voz = dir.join("voz.wav");
    wav_seno(&voz, 9000, 96_000);
    let mapa = |has_audio: bool| ClipMap {
        schema: SCHEMA,
        hash: String::new(),
        analyzer: "fase3".into(),
        duration: 96_000,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio,
    };
    Project {
        schema: SCHEMA,
        seed: 7,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: w as u32,
            height: h as u32,
            fps: Rational { num: 30, den: 1 },
        },
        music,
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "fase3".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![
            Asset { id: "video".into(), path: video, map: mapa(false) },
            Asset { id: "voz".into(), path: voz, map: mapa(true) },
        ],
        tracks: vec![
            Track {
                id: 1,
                kind: TrackKind::Video,
                clips: vec![Clip {
                    id: 101,
                    asset_id: "video".into(),
                    start_frame: 0,
                    frames: 60,
                    source_start: 0,
                    locked: false,
                }],
            },
            Track {
                id: 2,
                kind: TrackKind::Audio,
                clips: vec![Clip {
                    id: 201,
                    asset_id: "voz".into(),
                    start_frame: 0,
                    frames: 60,
                    source_start: 0,
                    locked: false,
                }],
            },
        ],
        commands: vec![],
        notes: vec![],
        params,
    }
}

fn num(v: f64) -> ParamValue {
    ParamValue::Num { v }
}
fn txt(v: &str) -> ParamValue {
    ParamValue::Text { v: v.into() }
}
fn params(pares: &[(&str, ParamValue)]) -> BTreeMap<String, ParamValue> {
    pares.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn rms_canal(pcm: &Pcm, canal: usize) -> f64 {
    let canales = pcm.channels as usize;
    let valores: Vec<f64> = pcm
        .data
        .iter()
        .skip(canal)
        .step_by(canales)
        .map(|v| f64::from(*v))
        .collect();
    (valores.iter().map(|v| v * v).sum::<f64>() / valores.len() as f64).sqrt()
}

/// 5.1 de buses real: voz atrás (surround +1) con centro/LFE y
/// música al frente. La energía de la voz debe vivir en Ls/Rs,
/// no en L/R (eso sería upmix), y el recibo lo declara.
#[test]
fn mezcla_51_buses_real_y_monitor() {
    let dir = tmpdir("51buses");
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("export|proyecto|canales", txt("5.1")),
            ("audio|proyecto|lufs", num(-30.0)),
            ("audio|track:2|surround", num(1.0)),
            ("audio|track:2|centro", num(0.5)),
            ("audio|track:2|lfe", num(0.25)),
            ("audio|musica|gain_db", num(-24.0)),
        ]),
    );
    let out = dir.join("master51.y4m");
    let (informe, recibo, _) = entregar_desde_params(&p, &out, Some(true), None, 1).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{recibo:?}");
    assert_eq!(informe.qc.canales_audio, 6);
    let mezcla51 = informe.qc.mezcla51.clone().expect("mezcla51 declarada");
    assert!(mezcla51.contains("buses real"), "{mezcla51}");
    assert_eq!(informe.qc.niveles_canales_db.len(), 6);
    let wav = informe
        .archivos
        .iter()
        .map(|a| a.path.clone())
        .find(|p| p.extension().is_some_and(|e| e == "wav"))
        .unwrap();
    let pcm = native::read_wav48_canales(&wav).unwrap();
    assert_eq!(pcm.channels, 6);
    let (l, r, c, lfe, ls, rs) = (
        rms_canal(&pcm, 0),
        rms_canal(&pcm, 1),
        rms_canal(&pcm, 2),
        rms_canal(&pcm, 3),
        rms_canal(&pcm, 4),
        rms_canal(&pcm, 5),
    );
    println!("5.1 buses RMS L={l:.0} R={r:.0} C={c:.0} LFE={lfe:.0} Ls={ls:.0} Rs={rs:.0}");
    // Voz atrás: traseros dominan sobre frontales (música -24 dB).
    assert!(ls > l * 3.0 && rs > r * 3.0, "Ls/Rs dominan: {ls}/{l} {rs}/{r}");
    // Centro = mono voz * 0.5; LFE = mono * 0.25 (ratio ~2).
    assert!(c > 0.0 && lfe > 0.0 && (c / lfe - 2.0).abs() < 0.35, "C/LFE {c}/{lfe}");
    // Monitor Lo/Ro: estéreo con la voz trasera presente.
    let monitor = monitor_51_a_estereo(&pcm);
    assert_eq!(monitor.channels, 2);
    assert!(rms_canal(&monitor, 0) > l, "monitor recoge traseros");
    let niveles = niveles_canales_db(&pcm);
    assert!(niveles[4] > niveles[0], "nivel Ls > L: {niveles:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// MP4 máster PCM 5.1: layout chan y reparseo con 6 canales.
#[test]
fn mp4_pcm_51_entero() {
    let dir = tmpdir("mp451");
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("mp4_pcm")),
            ("export|proyecto|canales", txt("5.1")),
            ("audio|proyecto|lufs", num(-30.0)),
            ("audio|bus:voz|surround", num(0.5)),
        ]),
    );
    let out = dir.join("master51.mp4");
    let (informe, recibo, _) = entregar_desde_params(&p, &out, Some(true), None, 1).unwrap();
    assert!(recibo.abstenciones.is_empty(), "{recibo:?}");
    assert_eq!(informe.qc.canales_audio, 6);
    assert!(informe.qc.detalle.contains("6 canales"), "{}", informe.qc.detalle);
    let bytes = std::fs::read(&out).unwrap();
    assert!(
        bytes.windows(4).any(|w| w == b"chan"),
        "caja chan de layout 5.1 en el MP4"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// VFR racional: máster con sidecar exacto, preview = export y
/// abstención sin resampleo si el racional no cae en 48 kHz.
#[test]
fn vfr_racional_master_preview_y_abstencion() {
    let dir = tmpdir("vfrrac");
    // 60 cuadros: duraciones alternas 1/24 y 1/60 s exactas en 48k.
    let mut pts_txt = String::from("[");
    let mut muestra = 0u64;
    let mut pts = Vec::new();
    for i in 0..60 {
        pts.push(muestra);
        pts_txt.push_str(&format!("[{muestra},48000],"));
        muestra += if i % 2 == 0 { 2000 } else { 800 };
    }
    pts_txt.pop();
    pts_txt.push(']');
    let p = proyecto(
        &dir,
        params(&[
            ("export|proyecto|preset", txt("master_y4m_wav")),
            ("audio|proyecto|lufs", num(-30.0)),
            ("export|proyecto|vfr", txt(&pts_txt)),
        ]),
    );
    let consumo = consumir_params(&p);
    assert!(consumo.recibo.abstenciones.is_empty(), "{:?}", consumo.recibo);
    assert_eq!(consumo.opciones.pts_vfr.as_deref(), Some(pts.as_slice()));
    // Preview = export: mismo cuadro en el mismo instante.
    for (i, &pt) in pts.iter().enumerate() {
        assert_eq!(cuadro_vfr_en_muestra(&pts, pt), Some(i));
        assert_eq!(cuadro_preview_en_muestra(&p, pt), i as u64);
        if i + 1 < pts.len() {
            assert_eq!(cuadro_preview_en_muestra(&p, pts[i + 1] - 1), i as u64);
        }
    }
    let out = dir.join("vfr.y4m");
    let (informe, _, _) = entregar_desde_params(&p, &out, Some(true), None, 1).unwrap();
    assert_eq!(informe.qc.pts_vfr.as_deref(), Some(pts.as_slice()));
    let sidecar = out.with_extension("vfr.json");
    assert!(sidecar.exists(), "sidecar .vfr.json del máster");
    let doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    let leidos: Vec<u64> = doc["pts_muestras48k"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(leidos, pts);
    assert!(
        informe.archivos.iter().any(|a| a.path == sidecar),
        "sidecar con sha256 en archivos QC"
    );
    // Racional que no cae en 48 kHz (1/7 s): abstención nombrada.
    let p_malo = proyecto(
        &dir,
        params(&[("export|proyecto|vfr", txt("[[0,1],[1,7],[2,7]]"))]),
    );
    let consumo = consumir_params(&p_malo);
    assert!(consumo.opciones.pts_vfr.is_none());
    assert!(
        consumo
            .recibo
            .abstenciones
            .join("\n")
            .contains("no se resamplea"),
        "{:?}",
        consumo.recibo
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Cola viva: progreso en cuadros sondeable, cancelación
/// intra-trabajo con parcial retirado y reanudación que
/// completa sin sobrescribir lo hecho.
#[test]
fn cola_cancelacion_intra_y_reanudacion() {
    let dir = tmpdir("colaviva");
    let p = proyecto(&dir, params(&[("audio|proyecto|lufs", num(-30.0))]));
    let entregas = dir.join("entregas");
    let trabajos = vec![
        TrabajoColaParams {
            salida: "uno.y4m".into(),
            preset: Some(douno_export::PresetNativo::MasterY4mWav),
            draft: Some(true),
        },
        TrabajoColaParams {
            salida: "dos.mp4".into(),
            preset: Some(douno_export::PresetNativo::Mp4Distribucion),
            draft: Some(true),
        },
    ];
    // Cancelar en cuanto el progreso en cuadros avance.
    let cancelar = Arc::new(AtomicBool::new(false));
    let progreso = Arc::new(Mutex::new(ProgresoCola::default()));
    let (c2, pr2) = (cancelar.clone(), progreso.clone());
    let vigia = std::thread::spawn(move || {
        for _ in 0..2000 {
            let (hechos, total) = {
                let g = pr2.lock().unwrap();
                (g.cuadros_hechos, g.cuadros_total)
            };
            if total > 0 && hechos > 0 {
                c2.store(true, Ordering::SeqCst);
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        false
    });
    let (informe, _) = entregar_cola_desde_params_con_control(
        &p,
        &entregas,
        1,
        Some(trabajos.clone()),
        cancelar,
        progreso.clone(),
    )
    .unwrap();
    let vio_progreso = vigia.join().unwrap();
    println!(
        "cola cancelada: vio_progreso={vio_progreso} estados={:?}",
        informe.trabajos.iter().map(|(id, e)| (id.clone(), e.nombre())).collect::<Vec<_>>()
    );
    assert!(informe.cancelada, "cola cancelada intra-trabajo");
    assert!(
        informe
            .trabajos
            .iter()
            .any(|(_, e)| matches!(e, EstadoTrabajo::Cancelado)),
        "algún trabajo cancelado: {:?}",
        informe.trabajos
    );
    // Sin parciales del trabajo cancelado.
    for (id, estado) in &informe.trabajos {
        if matches!(estado, EstadoTrabajo::Cancelado) {
            let nombre = id.rsplit('-').next().unwrap();
            assert!(
                !entregas.join(nombre).exists(),
                "parcial retirado de {nombre}"
            );
        }
    }
    assert!(informe.manifiesto.exists());
    // Reanudar sin cancelar: completa; lo hecho se recupera.
    let cancelar2 = Arc::new(AtomicBool::new(false));
    let progreso2 = Arc::new(Mutex::new(ProgresoCola::default()));
    let (informe2, _) = entregar_cola_desde_params_con_control(
        &p,
        &entregas,
        1,
        Some(trabajos),
        cancelar2,
        progreso2.clone(),
    )
    .unwrap();
    assert_eq!(informe2.hechos(), 2, "{:?}", informe2.trabajos);
    assert!(!informe2.cancelada);
    let pr = progreso2.lock().unwrap();
    assert_eq!(pr.terminados, 2);
    assert!(pr.porcentaje() > 99.0, "progreso final {}", pr.porcentaje());
    std::fs::remove_dir_all(dir).unwrap();
}
