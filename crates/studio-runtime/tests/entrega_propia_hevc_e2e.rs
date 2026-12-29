//! E2E journal multi-clip HEVC + encoder propio de principio a
//! fin: tres clips HEVC+AAC (fixtures base64, sin binarios en el
//! árbol) se importan al journal con el motor propio, se montan
//! en la pista, se journala la entrega y `entrega-propia`
//! (superficie CLI y biblioteca) entrega el MP4 comprimido propio
//! con QC. Nada de FFmpeg en el camino: importación nativa,
//! decodificación de cámara propia, composición/mezcla propias y
//! encoder de distribución propio, verificado re-decodificando
//! lo producido con el motor propio.

use douno_studio::{commands, cut_room, entrega_propia, media_ingestion, panel, primitivas, Runner};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

fn b64(texto: &str) -> Vec<u8> {
    let mut tabla = [255u8; 256];
    for (i, c) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        .iter()
        .enumerate()
    {
        tabla[*c as usize] = i as u8;
    }
    let mut salida = Vec::new();
    let mut acumulador = 0u32;
    let mut bits = 0;
    for &c in texto.as_bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        acumulador = (acumulador << 6) | u32::from(tabla[c as usize]);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            salida.push((acumulador >> bits) as u8);
        }
    }
    salida
}

/// HEVC+AAC 160×90@30, 1,5 s (45 cuadros), color sólido y tono:
/// rojo 440 Hz, verde 554 Hz, azul 659 Hz, BT.709 declarado.
const CLIPS: [(&str, &str, &str); 3] = [
    ("rojo.mp4", "239b6205f70e352b158739818b20e8e5f2b04eff934c302f9e6b51bd196950f3", ROJO_B64),
    ("verde.mp4", "184c6ab44b7c75e511b50e7570bb49987978eea55b5575d39dbb079bb21c0356", VERDE_B64),
    ("azul.mp4", "84f4dd0c40f22e55a22bc736fb234288a650891eb97b2ed76e8a289e315886a4", AZUL_B64),
];

struct Fixture(PathBuf);
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn e2e_journal_multiclip_hevc_a_mp4_propio_con_qc() {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "studio-entrega-propia-hevc-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&dir).unwrap();
    let f = Fixture(dir);
    let mut archivos = Vec::new();
    for (nombre, sha, datos) in CLIPS {
        let path = f.0.join(nombre);
        fs::write(&path, b64(datos)).unwrap();
        assert_eq!(douno_media_io::hash(&path).unwrap(), sha, "{nombre}");
        // Importable entero con el motor propio: la superficie no
        // exige FFmpeg para este material.
        assert!(media_ingestion::importable_nativo(&path), "{nombre}");
        let info = douno_media_io::camara::inspeccionar(&path).unwrap();
        assert_eq!(info.codec_video.as_deref(), Some("Hevc"), "{nombre}");
        assert_eq!(info.codec_audio.as_deref(), Some("Aac"), "{nombre}");
        assert!(info.tiene_audio && info.cuadros == 45, "{nombre}: {info:?}");
        archivos.push(path);
    }

    // Journal nuevo e importación de los tres clips de una vez.
    let journal = f.0.join("journal");
    commands::create(&journal, "test").unwrap();
    let importado = cut_room::import(
        &journal,
        0,
        &archivos,
        90,
        false,
        false,
        &Runner::default(),
    )
    .unwrap();
    assert_eq!(importado.sources.len(), 3);
    let registros = media_ingestion::list(&importado.view.document).unwrap();
    for id in &importado.sources {
        assert_eq!(registros[id].frames, 45, "cuadros del registro {id}");
        assert!(registros[id].has_audio);
    }

    // Montaje: los tres clips en V1, cortes duros, sonido enlazado.
    let mut at = 0i64;
    for (n, id) in importado.sources.iter().enumerate() {
        let view = commands::view(&journal).unwrap();
        let (_clip, cambio) = cut_room::placement(&view, id, "V1", at, 0, None).unwrap();
        commands::commit(
            &journal,
            commands::Request {
                expected_revision: view.status.revision,
                request_id: format!("montar-{n}"),
                change: cambio,
            },
        )
        .unwrap();
        at += 45;
    }
    let view = commands::view(&journal).unwrap();
    assert_eq!(view.document.sequence.frames, 135, "3 clips de 45 cuadros");

    // Humo difuso de título journalado (Motion propio): entra
    // deslizándose, se disuelve, undo exacto y redo.
    let antes_humo = commands::status(&journal).unwrap();
    let op_humo = panel::op_humo_titulo(
        "humo:titulo",
        &panel::HumoTitulo {
            start: 15,
            end: 120,
            titulo: "Humo propio".into(),
            rgb_milli: [900, 900, 950],
            densidad_milli: 700,
            semilla: 42,
            entrada: 20,
            salida: 20,
            y_milli: 250,
            ancho_milli: 1400,
        },
    )
    .unwrap();
    let commit_humo = commands::commit(
        &journal,
        commands::Request {
            expected_revision: antes_humo.revision,
            request_id: "humo".into(),
            change: commands::Action::Edit { ops: vec![op_humo] },
        },
    )
    .unwrap();
    let accion_humo = |rev: u64, id: &str, change: commands::Action| {
        commands::commit(
            &journal,
            commands::Request {
                expected_revision: rev,
                request_id: id.into(),
                change,
            },
        )
        .unwrap()
    };
    accion_humo(antes_humo.revision + 1, "undo-humo", commands::Action::Undo);
    assert_eq!(
        commands::status(&journal).unwrap().document_sha256,
        antes_humo.document_sha256,
        "undo exacto del humo"
    );
    accion_humo(antes_humo.revision + 2, "redo-humo", commands::Action::Redo);
    assert_eq!(
        commands::status(&journal).unwrap().document_sha256,
        commit_humo.document_sha256
    );

    // Entrega journalada con preview/digest/undo exacto/redo.
    let antes = commands::status(&journal).unwrap();
    let op = primitivas::op_entrega_nativa(&primitivas::EntregaNativa {
        preset: Some("mp4_distribucion".into()),
        titulos: vec![primitivas::TituloEntrega {
            inicio: 15 * 1600,
            fin: 120 * 1600,
            texto: "Humo propio".into(),
        }],
        ..Default::default()
    })
    .unwrap();
    let preview = primitivas::preview(&journal, &op).unwrap();
    let approval = preview["approval_sha256"].as_str().unwrap().to_string();
    assert!(primitivas::commit(&journal, op.clone(), &"0".repeat(64)).is_err());
    let salida_commit = primitivas::commit(&journal, op, &approval).unwrap();
    let receipt: commands::Receipt =
        serde_json::from_value(salida_commit["receipt"].clone()).unwrap();
    let accion = |rev: u64, id: &str, change: commands::Action| {
        commands::commit(
            &journal,
            commands::Request {
                expected_revision: rev,
                request_id: id.into(),
                change,
            },
        )
        .unwrap()
    };
    accion(antes.revision + 1, "undo-entrega", commands::Action::Undo);
    assert_eq!(
        commands::status(&journal).unwrap().document_sha256,
        antes.document_sha256,
        "undo exacto"
    );
    accion(antes.revision + 2, "redo-entrega", commands::Action::Redo);
    assert_eq!(
        commands::status(&journal).unwrap().document_sha256,
        receipt.document_sha256
    );

    // Entrega propia: manda el preset journalado, sin argumento.
    let out = f.0.join("entrega.mp4");
    let informe = entrega_propia::entregar(&journal, None, &out).unwrap();
    println!("entrega propia HEVC: {informe}");
    assert_eq!(informe["estado"], "publicado", "{informe}");
    assert_eq!(informe["preset"], "mp4_distribucion");
    assert_eq!(informe["cuadros"], 135);
    assert_eq!(informe["capas_motion"], 5, "cinco bocanadas de humo");
    assert!(informe["titulos_quemados"].as_u64().unwrap() >= 1);
    assert_eq!(informe["muestras"], 216_000);
    assert_eq!(informe["geometria"], serde_json::json!([320, 180]));
    let lufs = informe["lufs_integrado"].as_f64().unwrap();
    assert!((lufs + 14.).abs() < 1., "volumen entregado {lufs}");
    assert!(
        informe["archivos"]
            .as_array()
            .unwrap()
            .iter()
            .all(|a| a["sha256"].as_str().unwrap().len() == 64)
    );
    // Nunca sobrescribe.
    assert!(entrega_propia::entregar(&journal, None, &out).is_err());

    // QC independiente re-decodificando lo producido, motor propio.
    let (info, cuadros, audio) = douno_media_io::distribucion::verificar(&out).unwrap();
    assert_eq!(cuadros, 135);
    assert_eq!(info.codec_video.as_deref(), Some("H264"));
    assert_eq!(info.codec_audio.as_deref(), Some("Aac"));
    assert!(
        audio[0].len().abs_diff(216_000)
            <= douno_media_io::distribucion::TOLERANCIA_MUESTRAS_AUDIO
    );
    // Sonido presente en los tres tercios (tono de cada clip).
    for tercio in 0..3 {
        let tramo = &audio[0][tercio * 72_000..(tercio + 1) * 72_000];
        let rms = (tramo.iter().map(|v| v * v).sum::<f32>() / tramo.len() as f32).sqrt();
        assert!(rms > 0.01, "tercio {tercio} sin sonido: rms {rms}");
    }
    // Color de cada plano en la salida: rojo, verde, azul.
    let rgb = douno_media_io::camara::video_rgb(&out, 64, 36, 2).unwrap();
    let tam = 64 * 36 * 3;
    let dominante = |cuadro: usize| {
        let px = &rgb[cuadro * tam..(cuadro + 1) * tam];
        let mut suma = [0u64; 3];
        for p in px.chunks_exact(3) {
            for c in 0..3 {
                suma[c] += p[c] as u64;
            }
        }
        suma
    };
    let (r, v, a) = (dominante(1), dominante(5), dominante(7));
    assert!(r[0] > r[1] && r[0] > r[2], "primer plano rojo: {r:?}");
    assert!(v[1] > v[0] && v[1] > v[2], "segundo plano verde: {v:?}");
    assert!(a[2] > a[0] && a[2] > a[1], "tercer plano azul: {a:?}");

    // La misma entrega desde la superficie CLI, preset explícito.
    let out_cli = f.0.join("entrega-cli.mp4");
    let salida_cli = std::process::Command::new(env!("CARGO_BIN_EXE_douno-studio"))
        .args(["entrega-propia"])
        .arg(&journal)
        .args(["mp4_distribucion"])
        .arg(&out_cli)
        .output()
        .unwrap();
    assert!(
        salida_cli.status.success(),
        "CLI entrega-propia: {}",
        String::from_utf8_lossy(&salida_cli.stderr)
    );
    let texto_cli = String::from_utf8(salida_cli.stdout).unwrap();
    let json_cli: serde_json::Value =
        serde_json::from_str(&texto_cli[texto_cli.find('{').unwrap()..]).unwrap();
    assert_eq!(json_cli["estado"], "publicado", "{json_cli}");
    assert_eq!(json_cli["cuadros"], 135);
    assert!(out_cli.is_file());
    let _ = Path::new(&out);
}

const ROJO_B64: &str = "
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
KzEyYml0IC0gSC4yNjUvSEVWQyBjb2RlYyAtIENvcHlyaWdodCAyMDEzLTIwMTggKGMpIE11bHRp
Y29yZXdhcmUsIEluYyAtIGh0dHA6Ly94MjY1Lm9yZyAtIG9wdGlvbnM6IGNwdWlkPTExMTEwMzkg
ZnJhbWUtdGhyZWFkcz0yIHdwcCBuby1wbW9kZSBuby1wbWUgbm8tcHNuciBuby1zc2ltIGxvZy1s
ZXZlbD0tMSBiaXRkZXB0aD04IGlucHV0LWNzcD0xIGZwcz0zMC8xIGlucHV0LXJlcz0xNjB4OTAg
aW50ZXJsYWNlPTAgdG90YWwtZnJhbWVzPTAgbGV2ZWwtaWRjPTAgaGlnaC10aWVyPTEgdWhkLWJk
PTAgcmVmPTEgbm8tYWxsb3ctbm9uLWNvbmZvcm1hbmNlIG5vLXJlcGVhdC1oZWFkZXJzIGFubmV4
YiBuby1hdWQgbm8taHJkIGluZm8gaGFzaD0wIG5vLXRlbXBvcmFsLWxheWVycyBvcGVuLWdvcCBt
aW4ta2V5aW50PTQga2V5aW50PTQ1IGdvcC1sb29rYWhlYWQ9MCBiZnJhbWVzPTMgYi1hZGFwdD0w
IGItcHlyYW1pZCBiZnJhbWUtYmlhcz0wIHJjLWxvb2thaGVhZD01IGxvb2thaGVhZC1zbGljZXM9
MCBzY2VuZWN1dD0wIGhpc3Qtc2NlbmVjdXQ9MCByYWRsPTAgbm8tc3BsaWNlIG5vLWludHJhLXJl
ZnJlc2ggY3R1PTMyIG1pbi1jdS1zaXplPTE2IG5vLXJlY3Qgbm8tYW1wIG1heC10dS1zaXplPTMy
IHR1LWludGVyLWRlcHRoPTEgdHUtaW50cmEtZGVwdGg9MSBsaW1pdC10dT0wIHJkb3EtbGV2ZWw9
MCBkeW5hbWljLXJkPTAuMDAgbm8tc3NpbS1yZCBuby1zaWduaGlkZSBuby10c2tpcCBuci1pbnRy
YT0wIG5yLWludGVyPTAgbm8tY29uc3RyYWluZWQtaW50cmEgc3Ryb25nLWludHJhLXNtb290aGlu
ZyBtYXgtbWVyZ2U9MiBsaW1pdC1yZWZzPTAgbm8tbGltaXQtbW9kZXMgbWU9MCBzdWJtZT0wIG1l
cmFuZ2U9NTcgdGVtcG9yYWwtbXZwIG5vLWZyYW1lLWR1cCBuby1obWUgbm8td2VpZ2h0cCBuby13
ZWlnaHRiIG5vLWFuYWx5emUtc3JjLXBpY3MgZGVibG9jaz0wOjAgbm8tc2FvIG5vLXNhby1ub24t
ZGVibG9jayByZD0yIHNlbGVjdGl2ZS1zYW89MCBlYXJseS1za2lwIHJza2lwIGZhc3QtaW50cmEg
bm8tdHNraXAtZmFzdCBuby1jdS1sb3NzbGVzcyBuby1iLWludHJhIG5vLXNwbGl0cmQtc2tpcCBy
ZHBlbmFsdHk9MCBwc3ktcmQ9Mi4wMCBwc3ktcmRvcT0wLjAwIG5vLXJkLXJlZmluZSBuby1sb3Nz
bGVzcyBjYnFwb2Zmcz0wIGNycXBvZmZzPTAgcmM9Y3JmIGNyZj0zNC4wIHFjb21wPTAuNjAgcXBz
dGVwPTQgc3RhdHMtd3JpdGU9MCBzdGF0cy1yZWFkPTAgaXByYXRpbz0xLjQwIHBicmF0aW89MS4z
MCBhcS1tb2RlPTEgYXEtc3RyZW5ndGg9MC4wMCBjdXRyZWUgem9uZS1jb3VudD0wIG5vLXN0cmlj
dC1jYnIgcWctc2l6ZT0zMiBuby1yYy1ncmFpbiBxcG1heD02OSBxcG1pbj0wIG5vLWNvbnN0LXZi
diBzYXI9MSBvdmVyc2Nhbj0wIHZpZGVvZm9ybWF0PTUgcmFuZ2U9MCBjb2xvcnByaW09MSB0cmFu
c2Zlcj0xIGNvbG9ybWF0cml4PTEgY2hyb21hbG9jPTAgZGlzcGxheS13aW5kb3c9MCBjbGw9MCww
IG1pbi1sdW1hPTAgbWF4LWx1bWE9MjU1IGxvZzItbWF4LXBvYy1sc2I9OCB2dWktdGltaW5nLWlu
Zm8gdnVpLWhyZC1pbmZvIHNsaWNlcz0xIG5vLW9wdC1xcC1wcHMgbm8tb3B0LXJlZi1saXN0LWxl
bmd0aC1wcHMgbm8tbXVsdGktcGFzcy1vcHQtcnBzIHNjZW5lY3V0LWJpYXM9MC4wNSBoaXN0LXRo
cmVzaG9sZD0wLjAzIG5vLW9wdC1jdS1kZWx0YS1xcCBuby1hcS1tb3Rpb24gbm8taGRyMTAgbm8t
aGRyMTAtb3B0IG5vLWRoZHIxMC1vcHQgbm8taWRyLXJlY292ZXJ5LXNlaSBhbmFseXNpcy1yZXVz
ZS1sZXZlbD0wIGFuYWx5c2lzLXNhdmUtcmV1c2UtbGV2ZWw9MCBhbmFseXNpcy1sb2FkLXJldXNl
LWxldmVsPTAgc2NhbGUtZmFjdG9yPTAgcmVmaW5lLWludHJhPTAgcmVmaW5lLWludGVyPTAgcmVm
aW5lLW12PTEgcmVmaW5lLWN0dS1kaXN0b3J0aW9uPTAgbm8tbGltaXQtc2FvIGN0dS1pbmZvPTAg
bm8tbG93cGFzcy1kY3QgcmVmaW5lLWFuYWx5c2lzLXR5cGU9MCBjb3B5LXBpYz0xIG1heC1hdXNp
emUtZmFjdG9yPTEuMCBuby1keW5hbWljLXJlZmluZSBuby1zaW5nbGUtc2VpIG5vLWhldmMtYXEg
bm8tc3Z0IG5vLWZpZWxkIHFwLWFkYXB0YXRpb24tcmFuZ2U9MS4wMCBzY2VuZWN1dC1hd2FyZS1x
cD0wY29uZm9ybWFuY2Utd2luZG93LW9mZnNldHMgcmlnaHQ9MCBib3R0b209MCBkZWNvZGVyLW1h
eC1yYXRlPTAgbm8tdmJ2LWxpdmUtbXVsdGktcGFzc4AAAAAKZmllbAEAAAAAE2NvbHJuY2x4AAIA
AgABAAAAABBwYXNwAAAAAQAAAAEAAAAUYnRydAAAAAAAABOKAAAAAAAAABhzdHRzAAAAAAAAAAEA
AAAtAAACAAAAABRzdHNzAAAAAAAAAAEAAAABAAAAOXNkdHAAAAAAIBAQGBgQEBgYEBAYGBAQGBgQ
EBgYEBAYGBAQGBgQEBgYEBAYGBAQGBgQEBgYAAABeGN0dHMAAAAAAAAALQAAAAEAAAQAAAAAAQAA
CgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAAC
AAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAA
AAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAA
AAABAAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAA
AAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAA
AQAACgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAAB
AAACAAAAAChzdHNjAAAAAAAAAAIAAAABAAAAAgAAAAEAAAACAAAAAQAAAAEAAADIc3RzegAAAAAA
AAAAAAAALQAAAB8AAAATAAAAEwAAABQAAAAUAAAAFAAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAA
ABQAAAAVAAAAFQAAABUAAAAUAAAAFQAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAA
FQAAABUAAAAUAAAAFQAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAU
AAAAFQAAABUAAAAVAAAAFAAAAMBzdGNvAAAAAAAAACwAAAAsAAAAzQAAAXUAAAIuAAAClAAAA0wA
AAO2AAAEdQAABNsAAAWdAAAGVQAABsEAAAeBAAAH6wAACKsAAAkXAAAJ1QAACkYAAAsIAAALygAA
DDcAAAz9AAANbAAADi0AAA6bAAAPaAAAEDoAABCzAAARiwAAEgQAABLoAAATaQAAFFwAABTkAAAV
5QAAFvUAABeGAAAYogAAGUAAABpRAAAa4gAAG/kAAB0QAAAdowAABbl0cmFrAAAAXHRraGQAAAAD
AAAAAAAAAAAAAAACAAAAAAABGUAAAAAAAAAAAAAAAAEBAAAAAAEAAAAAAAAAAAAAAAAAAAABAAAA
AAAAAAAAAAAAAABAAAAAAAAAAAAAAAAAAAAkZWR0cwAAABxlbHN0AAAAAAAAAAEAARlAAAAEAAAB
AAAAAAUxbWRpYQAAACBtZGhkAAAAAAAAAAAAAAAAAAC7gAABIABVxAAAAAAALWhkbHIAAAAAAAAA
AHNvdW4AAAAAAAAAAAAAAABTb3VuZEhhbmRsZXIAAAAE3G1pbmYAAAAQc21oZAAAAAAAAAAAAAAA
JGRpbmYAAAAcZHJlZgAAAAAAAAABAAAADHVybCAAAAABAAAEoHN0YmwAAAB+c3RzZAAAAAAAAAAB
AAAAbm1wNGEAAAAAAAAAAQAAAAAAAAAAAAIAEAAAAAC7gAAAAAAANmVzZHMAAAAAA4CAgCUAAgAE
gICAF0AVAAAAAAC7gAAAlo0FgICABRGQVuUABoCAgAECAAAAFGJ0cnQAAAAAAAC7gAAAlo0AAAAY
c3R0cwAAAAAAAAABAAAASAAABAAAAAHYc3RzYwAAAAAAAAAmAAAAAQAAAAEAAAABAAAAAgAAAAIA
AAABAAAABAAAAAEAAAABAAAABQAAAAIAAAABAAAABgAAAAEAAAABAAAABwAAAAIAAAABAAAACAAA
AAEAAAABAAAACQAAAAIAAAABAAAACwAAAAEAAAABAAAADAAAAAIAAAABAAAADQAAAAEAAAABAAAA
DgAAAAIAAAABAAAADwAAAAEAAAABAAAAEAAAAAIAAAABAAAAEQAAAAEAAAABAAAAEgAAAAIAAAAB
AAAAFAAAAAEAAAABAAAAFQAAAAIAAAABAAAAFgAAAAEAAAABAAAAFwAAAAIAAAABAAAAGAAAAAEA
AAABAAAAGQAAAAIAAAABAAAAGwAAAAEAAAABAAAAHAAAAAIAAAABAAAAHQAAAAEAAAABAAAAHgAA
AAIAAAABAAAAHwAAAAEAAAABAAAAIAAAAAIAAAABAAAAIQAAAAEAAAABAAAAIgAAAAIAAAABAAAA
JAAAAAEAAAABAAAAJQAAAAIAAAABAAAAJgAAAAEAAAABAAAAJwAAAAIAAAABAAAAKAAAAAEAAAAB
AAAAKQAAAAIAAAABAAAAKwAAAAEAAAABAAAALAAAAAUAAAABAAABNHN0c3oAAAAAAAAAAAAAAEgA
AABvAAAAQQAAAFQAAABTAAAAUgAAAFIAAABUAAAAUAAAAFUAAABUAAAAVgAAAFIAAABXAAAAVgAA
AFEAAABSAAAAVwAAAFgAAABUAAAAVQAAAFYAAABVAAAAVwAAAFgAAABSAAAAXAAAAFYAAABXAAAA
WAAAAFUAAABZAAAAWwAAAFYAAABaAAAAVAAAAFgAAABaAAAAXwAAAFkAAABcAAAAYQAAAGQAAABk
AAAAYAAAAGQAAABnAAAAaAAAAGwAAABqAAAAdQAAAHMAAAB4AAAAdAAAAHoAAACBAAAAfQAAAHsA
AACMAAAAiQAAAHwAAACAAAAAfQAAAIAAAACCAAAAgAAAAIIAAAB+AAAAhwAAAIAAAAB5AAAA1wAA
ALAAAADAc3RjbwAAAAAAAAAsAAAAXgAAAOAAAAGJAAACQgAAAqgAAANhAAADywAABIkAAATwAAAF
sgAABmoAAAbVAAAHlgAACAAAAAjAAAAJKwAACeoAAApbAAALHQAAC94AAAxMAAANEgAADYEAAA5B
AAAOsAAAD30AABBPAAAQxwAAEaAAABIZAAAS/QAAE30AABRxAAAU+QAAFfoAABcJAAAXmwAAGLcA
ABlVAAAaZQAAGvcAABwOAAAdJQAAHbcAAAAac2dwZAEAAAByb2xsAAAAAgAAAAH//wAAABxzYmdw
AAAAAHJvbGwAAAABAAAASAAAAAEAAABidWR0YQAAAFptZXRhAAAAAAAAACFoZGxyAAAAAAAAAABt
ZGlyYXBwbAAAAAAAAAAAAAAAAC1pbHN0AAAAJal0b28AAAAdZGF0YQAAAAEAAAAATGF2ZjYzLjE2
LjEwMA==
";

const VERDE_B64: &str = "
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
KGJ1aWxkIDE5OSkgLSAzLjUrMS1mMGMxMDIyYjY6W0xpbnV4XVtHQ0MgMTMuMi4wXVs2NCBiaXRd
IDhiaXQrMTBiaXQrMTJiaXQgLSBILjI2NS9IRVZDIGNvZGVjIC0gQ29weXJpZ2h0IDIwMTMtMjAx
OCAoYykgTXVsdGljb3Jld2FyZSwgSW5jIC0gaHR0cDovL3gyNjUub3JnIC0gb3B0aW9uczogY3B1
aWQ9MTExMTAzOSBmcmFtZS10aHJlYWRzPTIgd3BwIG5vLXBtb2RlIG5vLXBtZSBuby1wc25yIG5v
LXNzaW0gbG9nLWxldmVsPS0xIGJpdGRlcHRoPTggaW5wdXQtY3NwPTEgZnBzPTMwLzEgaW5wdXQt
cmVzPTE2MHg5MCBpbnRlcmxhY2U9MCB0b3RhbC1mcmFtZXM9MCBsZXZlbC1pZGM9MCBoaWdoLXRp
ZXI9MSB1aGQtYmQ9MCByZWY9MSBuby1hbGxvdy1ub24tY29uZm9ybWFuY2Ugbm8tcmVwZWF0LWhl
YWRlcnMgYW5uZXhiIG5vLWF1ZCBuby1ocmQgaW5mbyBoYXNoPTAgbm8tdGVtcG9yYWwtbGF5ZXJz
IG9wZW4tZ29wIG1pbi1rZXlpbnQ9NCBrZXlpbnQ9NDUgZ29wLWxvb2thaGVhZD0wIGJmcmFtZXM9
MyBiLWFkYXB0PTAgYi1weXJhbWlkIGJmcmFtZS1iaWFzPTAgcmMtbG9va2FoZWFkPTUgbG9va2Fo
ZWFkLXNsaWNlcz0wIHNjZW5lY3V0PTAgaGlzdC1zY2VuZWN1dD0wIHJhZGw9MCBuby1zcGxpY2Ug
bm8taW50cmEtcmVmcmVzaCBjdHU9MzIgbWluLWN1LXNpemU9MTYgbm8tcmVjdCBuby1hbXAgbWF4
LXR1LXNpemU9MzIgdHUtaW50ZXItZGVwdGg9MSB0dS1pbnRyYS1kZXB0aD0xIGxpbWl0LXR1PTAg
cmRvcS1sZXZlbD0wIGR5bmFtaWMtcmQ9MC4wMCBuby1zc2ltLXJkIG5vLXNpZ25oaWRlIG5vLXRz
a2lwIG5yLWludHJhPTAgbnItaW50ZXI9MCBuby1jb25zdHJhaW5lZC1pbnRyYSBzdHJvbmctaW50
cmEtc21vb3RoaW5nIG1heC1tZXJnZT0yIGxpbWl0LXJlZnM9MCBuby1saW1pdC1tb2RlcyBtZT0w
IHN1Ym1lPTAgbWVyYW5nZT01NyB0ZW1wb3JhbC1tdnAgbm8tZnJhbWUtZHVwIG5vLWhtZSBuby13
ZWlnaHRwIG5vLXdlaWdodGIgbm8tYW5hbHl6ZS1zcmMtcGljcyBkZWJsb2NrPTA6MCBuby1zYW8g
bm8tc2FvLW5vbi1kZWJsb2NrIHJkPTIgc2VsZWN0aXZlLXNhbz0wIGVhcmx5LXNraXAgcnNraXAg
ZmFzdC1pbnRyYSBuby10c2tpcC1mYXN0IG5vLWN1LWxvc3NsZXNzIG5vLWItaW50cmEgbm8tc3Bs
aXRyZC1za2lwIHJkcGVuYWx0eT0wIHBzeS1yZD0yLjAwIHBzeS1yZG9xPTAuMDAgbm8tcmQtcmVm
aW5lIG5vLWxvc3NsZXNzIGNicXBvZmZzPTAgY3JxcG9mZnM9MCByYz1jcmYgY3JmPTM0LjAgcWNv
bXA9MC42MCBxcHN0ZXA9NCBzdGF0cy13cml0ZT0wIHN0YXRzLXJlYWQ9MCBpcHJhdGlvPTEuNDAg
cGJyYXRpbz0xLjMwIGFxLW1vZGU9MSBhcS1zdHJlbmd0aD0wLjAwIGN1dHJlZSB6b25lLWNvdW50
PTAgbm8tc3RyaWN0LWNiciBxZy1zaXplPTMyIG5vLXJjLWdyYWluIHFwbWF4PTY5IHFwbWluPTAg
bm8tY29uc3QtdmJ2IHNhcj0xIG92ZXJzY2FuPTAgdmlkZW9mb3JtYXQ9NSByYW5nZT0wIGNvbG9y
cHJpbT0xIHRyYW5zZmVyPTEgY29sb3JtYXRyaXg9MSBjaHJvbWFsb2M9MCBkaXNwbGF5LXdpbmRv
dz0wIGNsbD0wLDAgbWluLWx1bWE9MCBtYXgtbHVtYT0yNTUgbG9nMi1tYXgtcG9jLWxzYj04IHZ1
aS10aW1pbmctaW5mbyB2dWktaHJkLWluZm8gc2xpY2VzPTEgbm8tb3B0LXFwLXBwcyBuby1vcHQt
cmVmLWxpc3QtbGVuZ3RoLXBwcyBuby1tdWx0aS1wYXNzLW9wdC1ycHMgc2NlbmVjdXQtYmlhcz0w
LjA1IGhpc3QtdGhyZXNob2xkPTAuMDMgbm8tb3B0LWN1LWRlbHRhLXFwIG5vLWFxLW1vdGlvbiBu
by1oZHIxMCBuby1oZHIxMC1vcHQgbm8tZGhkcjEwLW9wdCBuby1pZHItcmVjb3Zlcnktc2VpIGFu
YWx5c2lzLXJldXNlLWxldmVsPTAgYW5hbHlzaXMtc2F2ZS1yZXVzZS1sZXZlbD0wIGFuYWx5c2lz
LWxvYWQtcmV1c2UtbGV2ZWw9MCBzY2FsZS1mYWN0b3I9MCByZWZpbmUtaW50cmE9MCByZWZpbmUt
aW50ZXI9MCByZWZpbmUtbXY9MSByZWZpbmUtY3R1LWRpc3RvcnRpb249MCBuby1saW1pdC1zYW8g
Y3R1LWluZm89MCBuby1sb3dwYXNzLWRjdCByZWZpbmUtYW5hbHlzaXMtdHlwZT0wIGNvcHktcGlj
PTEgbWF4LWF1c2l6ZS1mYWN0b3I9MS4wIG5vLWR5bmFtaWMtcmVmaW5lIG5vLXNpbmdsZS1zZWkg
bm8taGV2Yy1hcSBuby1zdnQgbm8tZmllbGQgcXAtYWRhcHRhdGlvbi1yYW5nZT0xLjAwIHNjZW5l
Y3V0LWF3YXJlLXFwPTBjb25mb3JtYW5jZS13aW5kb3ctb2Zmc2V0cyByaWdodD0wIGJvdHRvbT0w
IGRlY29kZXItbWF4LXJhdGU9MCBuby12YnYtbGl2ZS1tdWx0aS1wYXNzgAAAAApmaWVsAQAAAAAT
Y29scm5jbHgAAgACAAEAAAAAEHBhc3AAAAABAAAAAQAAABRidHJ0AAAAAAAAE4oAAAAAAAAAGHN0
dHMAAAAAAAAAAQAAAC0AAAIAAAAAFHN0c3MAAAAAAAAAAQAAAAEAAAA5c2R0cAAAAAAgEBAYGBAQ
GBgQEBgYEBAYGBAQGBgQEBgYEBAYGBAQGBgQEBgYEBAYGBAQGBgAAAF4Y3R0cwAAAAAAAAAtAAAA
AQAABAAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAAAAAB
AAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEA
AAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAAAQAA
CgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAAC
AAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAA
AAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAA
AAABAAAAAAAAAAEAAAIAAAAAKHN0c2MAAAAAAAAAAgAAAAEAAAACAAAAAQAAAAIAAAABAAAAAQAA
AMhzdHN6AAAAAAAAAAAAAAAtAAAAHwAAABMAAAATAAAAFAAAABQAAAAUAAAAFQAAABUAAAAUAAAA
FQAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAAFQAAABUAAAAV
AAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAAFQAAABUAAAAVAAAAFAAAABUA
AAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAAwHN0Y28AAAAAAAAALAAAACwAAADaAAABdAAA
Ai0AAAKSAAADUgAAA8AAAAR9AAAE5wAABacAAAZhAAAGywAAB4cAAAfzAAAIuAAACSUAAAnrAAAK
WwAACx8AAAvlAAAMUgAADR4AAA2QAAAOYgAADtIAAA+fAAAQcgAAEOUAABG6AAASNgAAExQAABOS
AAAUfAAAFQIAABYHAAAXFwAAF6sAABjRAAAZZgAAGnkAABsOAAAcIgAAHTsAAB3HAAAFuXRyYWsA
AABcdGtoZAAAAAMAAAAAAAAAAAAAAAIAAAAAAAEZQAAAAAAAAAAAAAAAAQEAAAAAAQAAAAAAAAAA
AAAAAAAAAAEAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAACRlZHRzAAAAHGVsc3QAAAAAAAAA
AQABGUAAAAQAAAEAAAAABTFtZGlhAAAAIG1kaGQAAAAAAAAAAAAAAAAAALuAAAEgAFXEAAAAAAAt
aGRscgAAAAAAAAAAc291bgAAAAAAAAAAAAAAAFNvdW5kSGFuZGxlcgAAAATcbWluZgAAABBzbWhk
AAAAAAAAAAAAAAAkZGluZgAAABxkcmVmAAAAAAAAAAEAAAAMdXJsIAAAAAEAAASgc3RibAAAAH5z
dHNkAAAAAAAAAAEAAABubXA0YQAAAAAAAAABAAAAAAAAAAAAAgAQAAAAALuAAAAAAAA2ZXNkcwAA
AAADgICAJQACAASAgIAXQBUAAAAAALuAAACX7wWAgIAFEZBW5QAGgICAAQIAAAAUYnRydAAAAAAA
ALuAAACX7wAAABhzdHRzAAAAAAAAAAEAAABIAAAEAAAAAdhzdHNjAAAAAAAAACYAAAABAAAAAQAA
AAEAAAACAAAAAgAAAAEAAAAEAAAAAQAAAAEAAAAFAAAAAgAAAAEAAAAGAAAAAQAAAAEAAAAHAAAA
AgAAAAEAAAAIAAAAAQAAAAEAAAAJAAAAAgAAAAEAAAALAAAAAQAAAAEAAAAMAAAAAgAAAAEAAAAN
AAAAAQAAAAEAAAAOAAAAAgAAAAEAAAAPAAAAAQAAAAEAAAAQAAAAAgAAAAEAAAARAAAAAQAAAAEA
AAASAAAAAgAAAAEAAAAUAAAAAQAAAAEAAAAVAAAAAgAAAAEAAAAWAAAAAQAAAAEAAAAXAAAAAgAA
AAEAAAAYAAAAAQAAAAEAAAAZAAAAAgAAAAEAAAAbAAAAAQAAAAEAAAAcAAAAAgAAAAEAAAAdAAAA
AQAAAAEAAAAeAAAAAgAAAAEAAAAfAAAAAQAAAAEAAAAgAAAAAgAAAAEAAAAhAAAAAQAAAAEAAAAi
AAAAAgAAAAEAAAAkAAAAAQAAAAEAAAAlAAAAAgAAAAEAAAAmAAAAAQAAAAEAAAAnAAAAAgAAAAEA
AAAoAAAAAQAAAAEAAAApAAAAAgAAAAEAAAArAAAAAQAAAAEAAAAsAAAABQAAAAEAAAE0c3RzegAA
AAAAAAAAAAAASAAAAHwAAAAyAAAAVQAAAFMAAABSAAAAUQAAAFcAAABVAAAAWQAAAFUAAABTAAAA
VgAAAFQAAABXAAAAUwAAAFIAAABVAAAAUgAAAFYAAABXAAAAWAAAAFgAAABYAAAAWQAAAFkAAABb
AAAAVwAAAFgAAABXAAAAWgAAAFkAAABbAAAAXAAAAF0AAABeAAAAXwAAAFwAAABcAAAAXAAAAF0A
AABhAAAAXgAAAF8AAABiAAAAZwAAAGQAAABlAAAAaQAAAGwAAABqAAAAcQAAAHsAAAB1AAAAfAAA
AH8AAACAAAAAiwAAAIYAAACAAAAAgAAAAH4AAACBAAAAfAAAAIMAAACGAAAAfgAAAHcAAACSAAAA
egAAAH8AAADcAAAAwAAAAMBzdGNvAAAAAAAAACwAAABeAAAA7QAAAYgAAAJBAAACpgAAA2cAAAPV
AAAEkQAABPwAAAW8AAAGdgAABt8AAAecAAAICAAACM0AAAk5AAAKAAAACnAAAAs0AAAL+QAADGcA
AA0zAAANpQAADnYAAA7nAAAPtAAAEIcAABD5AAARzwAAEksAABMpAAATpgAAFJEAABUXAAAWHAAA
FysAABfAAAAY5gAAGXsAABqNAAAbIwAAHDcAAB1QAAAd2wAAABpzZ3BkAQAAAHJvbGwAAAACAAAA
Af//AAAAHHNiZ3AAAAAAcm9sbAAAAAEAAABIAAAAAQAAAGJ1ZHRhAAAAWm1ldGEAAAAAAAAAIWhk
bHIAAAAAAAAAAG1kaXJhcHBsAAAAAAAAAAAAAAAALWlsc3QAAAAlqXRvbwAAAB1kYXRhAAAAAQAA
AABMYXZmNjMuMTYuMTAw
";

const AZUL_B64: &str = "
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
XVs2NCBiaXRdIDhiaXQrMTBiaXQrMTJiaXQgLSBILjI2NS9IRVZDIGNvZGVjIC0gQ29weXJpZ2h0
IDIwMTMtMjAxOCAoYykgTXVsdGljb3Jld2FyZSwgSW5jIC0gaHR0cDovL3gyNjUub3JnIC0gb3B0
aW9uczogY3B1aWQ9MTExMTAzOSBmcmFtZS10aHJlYWRzPTIgd3BwIG5vLXBtb2RlIG5vLXBtZSBu
by1wc25yIG5vLXNzaW0gbG9nLWxldmVsPS0xIGJpdGRlcHRoPTggaW5wdXQtY3NwPTEgZnBzPTMw
LzEgaW5wdXQtcmVzPTE2MHg5MCBpbnRlcmxhY2U9MCB0b3RhbC1mcmFtZXM9MCBsZXZlbC1pZGM9
MCBoaWdoLXRpZXI9MSB1aGQtYmQ9MCByZWY9MSBuby1hbGxvdy1ub24tY29uZm9ybWFuY2Ugbm8t
cmVwZWF0LWhlYWRlcnMgYW5uZXhiIG5vLWF1ZCBuby1ocmQgaW5mbyBoYXNoPTAgbm8tdGVtcG9y
YWwtbGF5ZXJzIG9wZW4tZ29wIG1pbi1rZXlpbnQ9NCBrZXlpbnQ9NDUgZ29wLWxvb2thaGVhZD0w
IGJmcmFtZXM9MyBiLWFkYXB0PTAgYi1weXJhbWlkIGJmcmFtZS1iaWFzPTAgcmMtbG9va2FoZWFk
PTUgbG9va2FoZWFkLXNsaWNlcz0wIHNjZW5lY3V0PTAgaGlzdC1zY2VuZWN1dD0wIHJhZGw9MCBu
by1zcGxpY2Ugbm8taW50cmEtcmVmcmVzaCBjdHU9MzIgbWluLWN1LXNpemU9MTYgbm8tcmVjdCBu
by1hbXAgbWF4LXR1LXNpemU9MzIgdHUtaW50ZXItZGVwdGg9MSB0dS1pbnRyYS1kZXB0aD0xIGxp
bWl0LXR1PTAgcmRvcS1sZXZlbD0wIGR5bmFtaWMtcmQ9MC4wMCBuby1zc2ltLXJkIG5vLXNpZ25o
aWRlIG5vLXRza2lwIG5yLWludHJhPTAgbnItaW50ZXI9MCBuby1jb25zdHJhaW5lZC1pbnRyYSBz
dHJvbmctaW50cmEtc21vb3RoaW5nIG1heC1tZXJnZT0yIGxpbWl0LXJlZnM9MCBuby1saW1pdC1t
b2RlcyBtZT0wIHN1Ym1lPTAgbWVyYW5nZT01NyB0ZW1wb3JhbC1tdnAgbm8tZnJhbWUtZHVwIG5v
LWhtZSBuby13ZWlnaHRwIG5vLXdlaWdodGIgbm8tYW5hbHl6ZS1zcmMtcGljcyBkZWJsb2NrPTA6
MCBuby1zYW8gbm8tc2FvLW5vbi1kZWJsb2NrIHJkPTIgc2VsZWN0aXZlLXNhbz0wIGVhcmx5LXNr
aXAgcnNraXAgZmFzdC1pbnRyYSBuby10c2tpcC1mYXN0IG5vLWN1LWxvc3NsZXNzIG5vLWItaW50
cmEgbm8tc3BsaXRyZC1za2lwIHJkcGVuYWx0eT0wIHBzeS1yZD0yLjAwIHBzeS1yZG9xPTAuMDAg
bm8tcmQtcmVmaW5lIG5vLWxvc3NsZXNzIGNicXBvZmZzPTAgY3JxcG9mZnM9MCByYz1jcmYgY3Jm
PTM0LjAgcWNvbXA9MC42MCBxcHN0ZXA9NCBzdGF0cy13cml0ZT0wIHN0YXRzLXJlYWQ9MCBpcHJh
dGlvPTEuNDAgcGJyYXRpbz0xLjMwIGFxLW1vZGU9MSBhcS1zdHJlbmd0aD0wLjAwIGN1dHJlZSB6
b25lLWNvdW50PTAgbm8tc3RyaWN0LWNiciBxZy1zaXplPTMyIG5vLXJjLWdyYWluIHFwbWF4PTY5
IHFwbWluPTAgbm8tY29uc3QtdmJ2IHNhcj0xIG92ZXJzY2FuPTAgdmlkZW9mb3JtYXQ9NSByYW5n
ZT0wIGNvbG9ycHJpbT0xIHRyYW5zZmVyPTEgY29sb3JtYXRyaXg9MSBjaHJvbWFsb2M9MCBkaXNw
bGF5LXdpbmRvdz0wIGNsbD0wLDAgbWluLWx1bWE9MCBtYXgtbHVtYT0yNTUgbG9nMi1tYXgtcG9j
LWxzYj04IHZ1aS10aW1pbmctaW5mbyB2dWktaHJkLWluZm8gc2xpY2VzPTEgbm8tb3B0LXFwLXBw
cyBuby1vcHQtcmVmLWxpc3QtbGVuZ3RoLXBwcyBuby1tdWx0aS1wYXNzLW9wdC1ycHMgc2NlbmVj
dXQtYmlhcz0wLjA1IGhpc3QtdGhyZXNob2xkPTAuMDMgbm8tb3B0LWN1LWRlbHRhLXFwIG5vLWFx
LW1vdGlvbiBuby1oZHIxMCBuby1oZHIxMC1vcHQgbm8tZGhkcjEwLW9wdCBuby1pZHItcmVjb3Zl
cnktc2VpIGFuYWx5c2lzLXJldXNlLWxldmVsPTAgYW5hbHlzaXMtc2F2ZS1yZXVzZS1sZXZlbD0w
IGFuYWx5c2lzLWxvYWQtcmV1c2UtbGV2ZWw9MCBzY2FsZS1mYWN0b3I9MCByZWZpbmUtaW50cmE9
MCByZWZpbmUtaW50ZXI9MCByZWZpbmUtbXY9MSByZWZpbmUtY3R1LWRpc3RvcnRpb249MCBuby1s
aW1pdC1zYW8gY3R1LWluZm89MCBuby1sb3dwYXNzLWRjdCByZWZpbmUtYW5hbHlzaXMtdHlwZT0w
IGNvcHktcGljPTEgbWF4LWF1c2l6ZS1mYWN0b3I9MS4wIG5vLWR5bmFtaWMtcmVmaW5lIG5vLXNp
bmdsZS1zZWkgbm8taGV2Yy1hcSBuby1zdnQgbm8tZmllbGQgcXAtYWRhcHRhdGlvbi1yYW5nZT0x
LjAwIHNjZW5lY3V0LWF3YXJlLXFwPTBjb25mb3JtYW5jZS13aW5kb3ctb2Zmc2V0cyByaWdodD0w
IGJvdHRvbT0wIGRlY29kZXItbWF4LXJhdGU9MCBuby12YnYtbGl2ZS1tdWx0aS1wYXNzgAAAAApm
aWVsAQAAAAATY29scm5jbHgAAgACAAEAAAAAEHBhc3AAAAABAAAAAQAAABRidHJ0AAAAAAAAE4oA
AAAAAAAAGHN0dHMAAAAAAAAAAQAAAC0AAAIAAAAAFHN0c3MAAAAAAAAAAQAAAAEAAAA5c2R0cAAA
AAAgEBAYGBAQGBgQEBgYEBAYGBAQGBgQEBgYEBAYGBAQGBgQEBgYEBAYGBAQGBgAAAF4Y3R0cwAA
AAAAAAAtAAAAAQAABAAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAA
AQAABAAAAAABAAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAAB
AAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEA
AAIAAAAAAQAACgAAAAABAAAEAAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAA
AAAAAAABAAACAAAAAAEAAAoAAAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAAAQAACgAAAAABAAAE
AAAAAAEAAAAAAAAAAQAAAgAAAAABAAAKAAAAAAEAAAQAAAAAAQAAAAAAAAABAAACAAAAAAEAAAoA
AAAAAQAABAAAAAABAAAAAAAAAAEAAAIAAAAAKHN0c2MAAAAAAAAAAgAAAAEAAAACAAAAAQAAAAIA
AAABAAAAAQAAAMhzdHN6AAAAAAAAAAAAAAAtAAAAHwAAABMAAAATAAAAFAAAABQAAAAUAAAAFQAA
ABUAAAAUAAAAFQAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAA
FQAAABUAAAAVAAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAAFQAAABUAAAAV
AAAAFAAAABUAAAAVAAAAFQAAABQAAAAVAAAAFQAAABUAAAAUAAAAwHN0Y28AAAAAAAAALAAAACwA
AADZAAABjgAAAkoAAAKvAAADagAAA9IAAASKAAAE9QAABbQAAAZ1AAAG5QAAB6YAAAgRAAAI0gAA
CTwAAAn9AAAKZwAACyUAAAvpAAAMWAAADR4AAA2MAAAOVgAADsMAAA+VAAAQYAAAENQAABGsAAAS
IgAAEvsAABN3AAAUYgAAFOgAABXTAAAW4QAAF4IAABilAAAZMQAAGkcAABreAAAb8wAAHQYAAB2g
AAAFuXRyYWsAAABcdGtoZAAAAAMAAAAAAAAAAAAAAAIAAAAAAAEZQAAAAAAAAAAAAAAAAQEAAAAA
AQAAAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAEAAAAAAAAAAAAAAAAAAACRlZHRzAAAAHGVs
c3QAAAAAAAAAAQABGUAAAAQAAAEAAAAABTFtZGlhAAAAIG1kaGQAAAAAAAAAAAAAAAAAALuAAAEg
AFXEAAAAAAAtaGRscgAAAAAAAAAAc291bgAAAAAAAAAAAAAAAFNvdW5kSGFuZGxlcgAAAATcbWlu
ZgAAABBzbWhkAAAAAAAAAAAAAAAkZGluZgAAABxkcmVmAAAAAAAAAAEAAAAMdXJsIAAAAAEAAASg
c3RibAAAAH5zdHNkAAAAAAAAAAEAAABubXA0YQAAAAAAAAABAAAAAAAAAAAAAgAQAAAAALuAAAAA
AAA2ZXNkcwAAAAADgICAJQACAASAgIAXQBUAAAAAALuAAACW9QWAgIAFEZBW5QAGgICAAQIAAAAU
YnRydAAAAAAAALuAAACW9QAAABhzdHRzAAAAAAAAAAEAAABIAAAEAAAAAdhzdHNjAAAAAAAAACYA
AAABAAAAAQAAAAEAAAACAAAAAgAAAAEAAAAEAAAAAQAAAAEAAAAFAAAAAgAAAAEAAAAGAAAAAQAA
AAEAAAAHAAAAAgAAAAEAAAAIAAAAAQAAAAEAAAAJAAAAAgAAAAEAAAALAAAAAQAAAAEAAAAMAAAA
AgAAAAEAAAANAAAAAQAAAAEAAAAOAAAAAgAAAAEAAAAPAAAAAQAAAAEAAAAQAAAAAgAAAAEAAAAR
AAAAAQAAAAEAAAASAAAAAgAAAAEAAAAUAAAAAQAAAAEAAAAVAAAAAgAAAAEAAAAWAAAAAQAAAAEA
AAAXAAAAAgAAAAEAAAAYAAAAAQAAAAEAAAAZAAAAAgAAAAEAAAAbAAAAAQAAAAEAAAAcAAAAAgAA
AAEAAAAdAAAAAQAAAAEAAAAeAAAAAgAAAAEAAAAfAAAAAQAAAAEAAAAgAAAAAgAAAAEAAAAhAAAA
AQAAAAEAAAAiAAAAAgAAAAEAAAAkAAAAAQAAAAEAAAAlAAAAAgAAAAEAAAAmAAAAAQAAAAEAAAAn
AAAAAgAAAAEAAAAoAAAAAQAAAAEAAAApAAAAAgAAAAEAAAArAAAAAQAAAAEAAAAsAAAABQAAAAEA
AAE0c3RzegAAAAAAAAAAAAAASAAAAHsAAABJAAAAWQAAAFQAAABUAAAAUQAAAFQAAABTAAAAUwAA
AFIAAABRAAAAVwAAAFQAAABWAAAAVQAAAFcAAABbAAAAVQAAAFgAAABWAAAAVgAAAFYAAABVAAAA
VgAAAFcAAABVAAAAUwAAAFYAAABaAAAAVQAAAFsAAABbAAAAVgAAAFkAAABbAAAAWgAAAFkAAABe
AAAAXwAAAFwAAABaAAAAXwAAAF8AAABlAAAAYQAAAFwAAABoAAAAZwAAAHAAAABnAAAAcQAAAG8A
AABnAAAAegAAAH8AAACNAAAAigAAAIQAAAB3AAAAhwAAAHoAAACDAAAAgAAAAIAAAAB+AAAAgAAA
AIUAAAB/AAAAeAAAAIYAAADfAAAAwgAAAMBzdGNvAAAAAAAAACwAAABeAAAA7AAAAaIAAAJeAAAC
wwAAA38AAAPnAAAEngAABQoAAAXJAAAGigAABvkAAAe7AAAIJgAACOcAAAlQAAAKEgAACnwAAAs6
AAAL/QAADG0AAA0zAAANoQAADmoAAA7YAAAPqgAAEHUAABDoAAARwQAAEjcAABMQAAATiwAAFHcA
ABT9AAAV6AAAFvUAABeXAAAYugAAGUYAABpbAAAa8wAAHAgAAB0bAAAdtAAAABpzZ3BkAQAAAHJv
bGwAAAACAAAAAf//AAAAHHNiZ3AAAAAAcm9sbAAAAAEAAABIAAAAAQAAAGJ1ZHRhAAAAWm1ldGEA
AAAAAAAAIWhkbHIAAAAAAAAAAG1kaXJhcHBsAAAAAAAAAAAAAAAALWlsc3QAAAAlqXRvbwAAAB1k
YXRhAAAAAQAAAABMYXZmNjMuMTYuMTAw
";
