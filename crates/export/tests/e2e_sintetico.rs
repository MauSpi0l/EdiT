//! Flujo punta a punta con material sintético realista generado por FFmpeg:
//! importar → limpiar audio → montaje por estilo por referencia → color
//! (LUT hacia la paleta de referencia) → subtítulos por pausas → exportar
//! según preset de entrega, con QC automático del resultado.
//!
//! El material se genera en un directorio temporal (nada binario en el
//! repo): referencia de 3 planos de 2 s y material propio de 4 planos de
//! 2,5 s (testsrc2 con hue por plano), voz sintética por ráfagas con hum
//! de 50 Hz y ruido blanco, con 1 s inicial de solo ruido/hum como perfil.
//!
//! QC declarado: LUFS dentro de la tolerancia del preset, true-peak bajo
//! el techo, resolución/fps exactos, duración a un fotograma, subtítulos
//! presentes y re-extraíbles, y paridad preview/export medida en un
//! fotograma (MAE y PSNR con umbrales declarados abajo).
//!
//! Requiere ffmpeg/ffprobe (proveedor declarado de media-io): por eso va
//! `#[ignore]` como el resto de pruebas con FFmpeg del repo. Ejecutar:
//! `cargo test -j2 -p douno-export --test e2e_sintetico -- --ignored --nocapture`
//!
//! Coste: el preset E2E deriva del catálogo a 720p (dato versionado, mismo
//! objetivo/techo) para que la prueba corra en segundos; el catálogo
//! 1080p/4K se verifica en los unitarios de `douno-corrientes::presets`.
//! La exportación final y la preview van por la ruta unificada
//! `douno_export::entrega::exportar_con_preset` (preset + audio limpio +
//! LUT + subtítulos, abstención previa y QC del archivo producido); ya no
//! hay mux manual con el proveedor directo. También se verifica que un
//! preset 4K desde 720p se abstiene sin crear archivo y que un QC fallido
//! se declara fallido sin publicar.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use douno_core::{
    Asset, Clip, ClipMap, MusicMap, Project, Track, TrackKind, SCHEMA, SR,
};
use douno_corrientes::presets::{PresetEntrega, buscar};
use douno_export::entrega::{AudioLimpio, ErrorEntrega, OpcionesEntrega, exportar_con_preset};
use douno_studio::Runner;
use douno_studio::audio_cleanup::{Cleanup, clean};
use douno_studio::subtitles::{
    Document, Rules, activity_spans_ms, parse_srt, qc, time_texts, write_srt,
};
use douno_style_reference::{
    AnalyzeConfig, ApplyConfig, AudioSignal, Frame, Rational as RefRational, SourceClip,
    StyleProfile, VideoSignal, analyze_reference, propose,
};

/// Umbrales de paridad preview/export declarados (fotograma RGB24).
const PARIDAD_MAE_MAX: f64 = 8.0; // sobre 255 por canal
const PARIDAD_PSNR_MIN_DB: f64 = 27.0; // medido 28,34 dB con testsrc2 (muy ocupado) crf23 vs crf18

fn tmpdir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("edit-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg(args: &[String]) {
    let mut cmd = douno_media_io::ffmpeg();
    cmd.args(args);
    douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(300))
        .unwrap_or_else(|e| panic!("ffmpeg {args:?}: {e}"));
}

fn ffprobe_json(path: &Path) -> serde_json::Value {
    let mut cmd =
        Command::new(std::env::var_os("DOUNO_FFPROBE").unwrap_or_else(|| "ffprobe".into()));
    cmd.args([
        "-v",
        "error",
        "-show_streams",
        "-show_format",
        "-of",
        "json",
    ])
    .arg(path);
    let out = douno_media_io::checked_timeout(&mut cmd, Duration::from_secs(60)).unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

fn s(v: &str) -> String {
    v.to_string()
}

/// Genera referencia (3×2 s) y material (4×2,5 s) sintéticos deterministas.
fn generar(dir: &Path) -> (PathBuf, PathBuf) {
    let referencia = dir.join("referencia.mp4");
    let mut args: Vec<String> = vec![s("-v"), s("error"), s("-nostdin"), s("-y")];
    for _ in 0..3 {
        args.extend([
            s("-f"),
            s("lavfi"),
            s("-i"),
            s("testsrc2=size=1280x720:rate=30:duration=2"),
        ]);
    }
    args.extend([
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=220:sample_rate=48000:duration=6"),
        s("-filter_complex"),
        s(
            "[0:v]hue=h=0,format=yuv420p[v0];[1:v]hue=h=120,format=yuv420p[v1];\
           [2:v]hue=h=240,format=yuv420p[v2];[v0][v1][v2]concat=n=3:v=1:a=0[v];\
           [3:a]volume=0.15,aformat=channel_layouts=stereo[a]",
        ),
        s("-map"),
        s("[v]"),
        s("-map"),
        s("[a]"),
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
    ]);
    args.push(referencia.to_string_lossy().into_owned());
    ffmpeg(&args);

    let material = dir.join("material.mp4");
    let mut args: Vec<String> = vec![s("-v"), s("error"), s("-nostdin"), s("-y")];
    for _ in 0..4 {
        args.extend([
            s("-f"),
            s("lavfi"),
            s("-i"),
            s("testsrc2=size=1280x720:rate=30:duration=2.5"),
        ]);
    }
    args.extend([
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=180:sample_rate=48000:duration=10"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("sine=frequency=50:sample_rate=48000:duration=10"),
        s("-f"),
        s("lavfi"),
        s("-i"),
        s("anoisesrc=color=white:sample_rate=48000:duration=10:seed=42"),
        s("-filter_complex"),
        s(
            "[0:v]hue=h=20,format=yuv420p[v0];[1:v]hue=h=80,format=yuv420p[v1];\
           [2:v]hue=h=160,format=yuv420p[v2];[3:v]hue=h=300,format=yuv420p[v3];\
           [v0][v1][v2][v3]concat=n=4:v=1:a=0[v];\
           [4:a]volume='if(lt(t,1),0,if(lt(mod(t-1,2.25),1.5),0.35,0))':eval=frame[voz];\
           [5:a]volume=0.008[hum];[6:a]volume=0.006[ruido];\
           [voz][hum][ruido]amix=inputs=3:normalize=0,aformat=channel_layouts=stereo[a]",
        ),
        s("-map"),
        s("[v]"),
        s("-map"),
        s("[a]"),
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
    ]);
    args.push(material.to_string_lossy().into_owned());
    ffmpeg(&args);
    (referencia, material)
}

/// PCM estéreo f32 48 kHz decodificado por el proveedor.
fn decodificar_pcm(dir: &Path, path: &Path, nombre: &str) -> Vec<[f32; 2]> {
    let raw = dir.join(nombre);
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-i"),
        path.to_string_lossy().into_owned(),
        s("-vn"),
        s("-ar"),
        s("48000"),
        s("-ac"),
        s("2"),
        s("-f"),
        s("f32le"),
        raw.to_string_lossy().into_owned(),
    ]);
    let bytes = std::fs::read(&raw).unwrap();
    bytes
        .chunks_exact(8)
        .map(|c| {
            [
                f32::from_le_bytes(c[..4].try_into().unwrap()),
                f32::from_le_bytes(c[4..].try_into().unwrap()),
            ]
        })
        .collect()
}

/// Frames RGB24 a resolución de análisis (160×90, 10 fps).
fn decodificar_frames(dir: &Path, path: &Path, nombre: &str) -> Vec<Vec<u8>> {
    let raw = dir.join(nombre);
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-i"),
        path.to_string_lossy().into_owned(),
        s("-an"),
        s("-vf"),
        s("fps=10,scale=160:90"),
        s("-f"),
        s("rawvideo"),
        s("-pix_fmt"),
        s("rgb24"),
        raw.to_string_lossy().into_owned(),
    ]);
    let bytes = std::fs::read(&raw).unwrap();
    bytes
        .chunks_exact(160 * 90 * 3)
        .map(|c| c.to_vec())
        .collect()
}

fn analizar(frames: &[Vec<u8>], pcm: &[[f32; 2]]) -> douno_style_reference::ReferenceAnalysis {
    let fr: Vec<Frame> = frames.iter().map(|f| Frame { rgb: f }).collect();
    let video = VideoSignal {
        width: 160,
        height: 90,
        fps: RefRational::new(10, 1),
        frames: &fr,
    };
    let interleaved: Vec<f32> = pcm.iter().flat_map(|p| [p[0], p[1]]).collect();
    let audio = AudioSignal {
        sample_rate: 48_000,
        channels: 2,
        pcm: &interleaved,
    };
    analyze_reference(&video, Some(&audio), &AnalyzeConfig::default()).unwrap()
}

/// Preset E2E: derivado del catálogo (dato) a 720p para coste de prueba.
fn preset_e2e() -> PresetEntrega {
    let mut p = buscar("horizontal-1080p30").unwrap();
    p.id = "horizontal-720p30-e2e".to_string();
    p.ancho = 1280;
    p.alto = 720;
    p.bitrate_video_kbps = 8_000;
    p.validar().unwrap();
    p
}

#[test]
#[ignore = "requires FFmpeg and ffprobe; run with --ignored --nocapture"]
fn flujo_punta_a_punta_con_qc() {
    let dir = tmpdir();
    let preset = preset_e2e();
    let runner = Runner::default();

    // 1. Generar + importar (probe del proveedor).
    let (referencia, material) = generar(&dir);
    let (dur_muestras, tiene_audio) = douno_media_io::probe(&material).unwrap();
    assert!(tiene_audio);
    assert!(
        (dur_muestras as f64 / 48_000.0 - 10.0).abs() < 0.1,
        "duración material {dur_muestras}"
    );
    let probe_mat = ffprobe_json(&material);
    let v = probe_mat["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|st| st["codec_type"] == "video")
        .unwrap()
        .clone();
    assert_eq!(
        (v["width"].as_u64(), v["height"].as_u64()),
        (Some(1280), Some(720))
    );

    // 2. Limpiar audio: cadena de diálogo hacia el objetivo del preset,
    //    con el primer segundo (solo ruido/hum) como perfil de ruido.
    let pcm = decodificar_pcm(&dir, &material, "material.f32");
    let perfil_ruido = &pcm[..36_000]; // 0,75 s
    let mut limpieza = Cleanup::dialogue();
    limpieza.target_lufs = Some(preset.objetivo_lufs);
    limpieza.ceiling_dbtp = preset.techo_dbtp;
    let (limpio, informe) = clean(&pcm, Some(perfil_ruido), &limpieza, &runner).unwrap();
    assert_eq!(limpio.len(), pcm.len());
    let antes = informe.before.integrated_lufs.unwrap();
    let despues = informe.after.integrated_lufs.unwrap();
    let tp_despues = informe.after.true_peak_dbtp.unwrap();
    println!(
        "limpieza: etapas {:?}; LUFS {antes:.2} -> {despues:.2} (objetivo {:.1}); TP {tp_despues:.2} dBTP (techo {:.1})",
        informe.stages, preset.objetivo_lufs, preset.techo_dbtp
    );
    assert!((despues - preset.objetivo_lufs).abs() <= preset.tolerancia_lufs);
    assert!(tp_despues <= preset.techo_dbtp + 0.05);

    // 3. Montaje por estilo por referencia: perfil de la referencia,
    //    propuesta sobre los planos del material, aprobada por digest.
    let frames_ref = decodificar_frames(&dir, &referencia, "ref.rgb");
    let frames_mat = decodificar_frames(&dir, &material, "mat.rgb");
    let pcm_ref = decodificar_pcm(&dir, &referencia, "ref.f32");
    let analisis_ref = analizar(&frames_ref, &pcm_ref);
    let analisis_mat = analizar(&frames_mat, &pcm);
    println!(
        "referencia: {} planos {:?}s; material: {} planos {:?}s",
        analisis_ref.shots.len(),
        analisis_ref
            .shots
            .iter()
            .map(|x| x.duration_s)
            .collect::<Vec<_>>(),
        analisis_mat.shots.len(),
        analisis_mat
            .shots
            .iter()
            .map(|x| x.duration_s)
            .collect::<Vec<_>>()
    );
    assert!(
        analisis_ref.shots.len() >= 2,
        "la referencia debe dar ritmo"
    );
    assert!(analisis_mat.shots.len() >= 2, "el material debe dar planos");
    let perfil = StyleProfile::from_analysis("e2e-sintetica", &analisis_ref);
    let clips = SourceClip::from_analysis(&analisis_mat, "material");
    let propuesta = propose(
        &perfil,
        &clips,
        &analisis_mat.audio,
        analisis_mat.mean_color,
        analisis_mat.luma_std,
        &ApplyConfig {
            target_duration_s: Some(8.0),
            ..ApplyConfig::default()
        },
    )
    .unwrap();
    let digest = propuesta.digest.clone();
    let aprobada = propuesta.approve(&digest).unwrap();
    let segmentos = &aprobada.proposal.segments;
    assert!(segmentos.len() >= 2, "montaje con cortes: {segmentos:?}");
    // Inicio de cada plano del material en segundos (análisis a 10 fps).
    let inicios: std::collections::HashMap<String, f64> = analisis_mat
        .shots
        .iter()
        .enumerate()
        .map(|(i, sh)| (format!("material-{}", i + 1), sh.start_frame as f64 / 10.0))
        .collect();
    let duracion_montaje: f64 = segmentos
        .iter()
        .map(|sg| sg.source_out_s - sg.source_in_s)
        .sum();
    println!(
        "montaje: {} segmentos, {:.3}s, coste {:.3}; color: {}",
        segmentos.len(),
        duracion_montaje,
        aprobada.proposal.total_cost,
        aprobada.proposal.color.reason
    );
    assert!(duracion_montaje > 4.0 && duracion_montaje <= 8.5);

    // 4. Color: LUT de la propuesta como .cube, validada por douno-color.
    let lut = &aprobada.proposal.color.lut;
    let mut cube = format!(
        "LUT_3D_SIZE {}\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n",
        lut.size
    );
    for e in &lut.entries {
        cube.push_str(&format!("{:.6} {:.6} {:.6}\n", e[0], e[1], e[2]));
    }
    let cube_path = dir.join("estilo.cube");
    std::fs::write(&cube_path, &cube).unwrap();
    let lut_parseada = douno_color::advanced::Lut3d::parse(&cube).unwrap();
    assert_eq!(lut_parseada.size, lut.size);
    assert_eq!(lut_parseada.data.len(), lut.entries.len());

    // 5. Subtítulos: textos temporizados por pausas. La actividad se
    //    detecta sobre el material original: tras normalizar, el suelo
    //    de ruido limpio subiría por encima del umbral del detector y
    //    las pausas desaparecerían (medido: un solo tramo 0-10 s).
    let mono: Vec<f32> = pcm.iter().map(|p| (p[0] + p[1]) / 2.0).collect();
    let spans = activity_spans_ms(&mono);
    println!("actividad acústica: {spans:?}");
    assert!(spans.len() >= 3, "las pausas entre ráfagas deben verse: {spans:?}");
    let reglas = Rules {
        max_chars_per_line: preset.reglas_cue.max_caracteres_linea,
        ..Rules::default()
    };
    let textos = [
        "Primera frase del material sintético.",
        "Segunda frase, tras la pausa.",
        "Tercera frase para cerrar.",
    ];
    let cues = time_texts(&textos, &spans, &reglas).unwrap();
    assert_eq!(cues.len(), textos.len());
    let issues = qc(&cues, &reglas);
    assert!(issues.is_empty(), "QC subtítulos: {issues:?}");
    let srt_path = dir.join("subtitulos.srt");
    std::fs::write(
        &srt_path,
        write_srt(&Document {
            cues: cues.clone(),
            ..Default::default()
        }),
    )
    .unwrap();

    // 6. Proyecto del montaje aprobado: clips sobre el material con los
    //    inicios de plano del análisis; el audio limpio recortado al
    //    montaje sustituye a la mezcla en la ruta de entrega.
    let mut clips = Vec::new();
    let mut start_frame = 0u64;
    for (i, sg) in segmentos.iter().enumerate() {
        let frames = (((sg.source_out_s - sg.source_in_s) * 30.0).round() as u64).max(1);
        let samples = frames * (SR / 30);
        let source_start = (((inicios[&sg.clip_id] + sg.source_in_s) * SR as f64).round() as u64)
            .min(dur_muestras.saturating_sub(samples));
        clips.push(Clip {
            id: i as u64 + 1,
            asset_id: "material".to_string(),
            start_frame,
            frames,
            source_start,
            locked: false,
        });
        start_frame += frames;
    }
    let proyecto = Project {
        schema: SCHEMA,
        seed: 1,
        tone: "e2e".to_string(),
        profile: preset.output_profile(),
        // La ruta con preset usa el audio limpio; la música del proyecto
        // no entra en el grafo de entrega.
        music: material.clone(),
        music_map: MusicMap {
            schema: SCHEMA,
            hash: "material".to_string(),
            analyzer: "e2e".to_string(),
            sample_rate: SR,
            duration: dur_muestras,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![Asset {
            id: "material".to_string(),
            path: material.clone(),
            map: ClipMap {
                schema: SCHEMA,
                hash: "material".to_string(),
                analyzer: "e2e".to_string(),
                duration: dur_muestras,
                motion: vec![],
                scene_candidates: vec![],
                voice_candidates: vec![],
                has_audio: true,
            },
        }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips,
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    };
    let muestras_montaje = (start_frame * (SR / 30)) as usize;
    let audio_montaje = &limpio[..muestras_montaje.min(limpio.len())];
    let audio_path = dir.join("audio-limpio.f32");
    let bytes: Vec<u8> = audio_montaje
        .iter()
        .flat_map(|p| p.iter().flat_map(|x| x.to_le_bytes()))
        .collect();
    std::fs::write(&audio_path, bytes).unwrap();
    let opciones = |preset: PresetEntrega, draft: bool| OpcionesEntrega {
        preset,
        audio_limpio: Some(AudioLimpio {
            path: audio_path.clone(),
            // La limpieza de esta prueba no viene de un registro
            // journalado: sin digest de aprobación, declarado.
            digest_aprobacion: None,
        }),
        lut_cube: Some(cube_path.clone()),
        grade: None,
        subtitulos: Some(srt_path.clone()),
        draft,
    };

    // 7. Exportar final y preview por la ruta unificada: evaluación con
    //    abstención, ganancia del plan, LUT, mux de subtítulos y QC del
    //    archivo producido antes de publicar.
    let final_path = dir.join("entrega.mp4");
    let informe = exportar_con_preset(&proyecto, &final_path, &opciones(preset.clone(), false))
        .unwrap_or_else(|e| panic!("entrega final debió publicar: {e}"));
    println!(
        "plan {}: ganancia {:+.2} dB, LUFS predicho {:.2}, TP predicho {:.2} dBTP, escala {:.2}",
        informe.plan.preset_id,
        informe.plan.normalizacion.gain_db,
        informe.plan.normalizacion.predicted_lufs,
        informe.plan.normalizacion.predicted_true_peak_dbtp,
        informe.plan.escala
    );
    print!("{}", informe.qc.resumen());
    println!(
        "salida medida: {}x{} fps {}/{}, {:.3}s, LUFS {:?}, TP {:?} dBTP, subtítulos {}",
        informe.salida.ancho,
        informe.salida.alto,
        informe.salida.fps.num,
        informe.salida.fps.den,
        informe.salida.duracion_s,
        informe.salida.lufs_integrado,
        informe.salida.true_peak_dbtp,
        informe.salida.subtitulos_presentes
    );
    assert!(informe.qc.pasa_todo());
    assert_eq!(
        (informe.salida.ancho, informe.salida.alto),
        (preset.ancho, preset.alto)
    );

    let mut preset_preview = preset.clone();
    preset_preview.id = "horizontal-640x360-preview-e2e".to_string();
    preset_preview.ancho = 640;
    preset_preview.alto = 360;
    preset_preview.bitrate_video_kbps = 2_500;
    preset_preview.validar().unwrap();
    let preview_path = dir.join("preview.mp4");
    let informe_preview =
        exportar_con_preset(&proyecto, &preview_path, &opciones(preset_preview, true))
            .unwrap_or_else(|e| panic!("preview debió publicar: {e}"));
    print!("{}", informe_preview.qc.resumen());
    assert!(informe_preview.qc.pasa_todo());

    // 8. Abstención y QC fallido honestos: 4K desde 720p no califica
    //    (upscale) y una tolerancia LUFS imposible hace fallar el QC;
    //    en ambos casos no queda archivo publicado.
    let salida_4k = dir.join("entrega-4k.mp4");
    match exportar_con_preset(
        &proyecto,
        &salida_4k,
        &opciones(buscar("horizontal-4k30").unwrap(), true),
    ) {
        Err(ErrorEntrega::Abstencion(motivos)) => {
            println!("abstención 4K: {motivos:?}");
            assert!(motivos.iter().any(|m| m.contains("upscale")), "{motivos:?}");
        }
        otro => panic!("4K desde 720p debió abstenerse: {otro:?}"),
    }
    assert!(!salida_4k.exists(), "la abstención no crea archivo");

    let mut preset_imposible = preset.clone();
    preset_imposible.id = "horizontal-720p30-qc-falla-e2e".to_string();
    preset_imposible.objetivo_lufs = -13.5;
    preset_imposible.tolerancia_lufs = 0.0;
    let salida_qc = dir.join("entrega-qc-falla.mp4");
    match exportar_con_preset(&proyecto, &salida_qc, &opciones(preset_imposible, true)) {
        Err(ErrorEntrega::QcFallido(fallo)) => {
            print!("{}", fallo.qc.resumen());
            assert!(!fallo.qc.pasa_todo());
            assert!(
                fallo
                    .qc
                    .chequeos
                    .iter()
                    .any(|c| c.nombre == "lufs" && !c.pasa),
                "{}",
                fallo.qc.resumen()
            );
        }
        otro => panic!("QC imposible debió declararse fallido: {otro:?}"),
    }
    assert!(!salida_qc.exists(), "el QC fallido no publica archivo");

    // Subtítulos re-extraíbles con los textos intactos.
    let srt_extraido = dir.join("extraidos.srt");
    ffmpeg(&[
        s("-v"),
        s("error"),
        s("-nostdin"),
        s("-y"),
        s("-i"),
        final_path.to_string_lossy().into_owned(),
        s("-map"),
        s("0:s:0"),
        srt_extraido.to_string_lossy().into_owned(),
    ]);
    let doc = parse_srt(&std::fs::read_to_string(&srt_extraido).unwrap()).unwrap();
    assert_eq!(doc.cues.len(), textos.len());
    for (cue, texto) in doc.cues.iter().zip(&textos) {
        assert_eq!(cue.plain_text().replace('\n', " "), *texto);
    }

    // 9. Paridad preview/export: mismo fotograma, MAE/PSNR con umbral.
    let fotograma = |path: &Path, nombre: &str| -> Vec<u8> {
        let raw = dir.join(nombre);
        ffmpeg(&[
            s("-v"),
            s("error"),
            s("-nostdin"),
            s("-y"),
            s("-ss"),
            format!("{:.3}", duracion_montaje / 2.0),
            s("-i"),
            path.to_string_lossy().into_owned(),
            s("-frames:v"),
            s("1"),
            s("-vf"),
            s("scale=640:360"),
            s("-f"),
            s("rawvideo"),
            s("-pix_fmt"),
            s("rgb24"),
            raw.to_string_lossy().into_owned(),
        ]);
        std::fs::read(&raw).unwrap()
    };
    let f_final = fotograma(&final_path, "frame-final.rgb");
    let f_preview = fotograma(&preview_path, "frame-preview.rgb");
    assert_eq!(f_final.len(), 640 * 360 * 3);
    assert_eq!(f_final.len(), f_preview.len());
    let (mut suma_abs, mut suma_cuad) = (0f64, 0f64);
    for (a, b) in f_final.iter().zip(&f_preview) {
        let d = *a as f64 - *b as f64;
        suma_abs += d.abs();
        suma_cuad += d * d;
    }
    let n = f_final.len() as f64;
    let mae = suma_abs / n;
    let mse = suma_cuad / n;
    let psnr = if mse > 0.0 {
        10.0 * (255.0f64.powi(2) / mse).log10()
    } else {
        f64::INFINITY
    };
    println!(
        "paridad preview/export: MAE {mae:.3}/255 (máx {PARIDAD_MAE_MAX}), PSNR {psnr:.2} dB (mín {PARIDAD_PSNR_MIN_DB})"
    );
    assert!(mae <= PARIDAD_MAE_MAX, "MAE {mae}");
    assert!(psnr >= PARIDAD_PSNR_MIN_DB, "PSNR {psnr}");

    println!("E2E OK: artefactos en {}", dir.display());
}
