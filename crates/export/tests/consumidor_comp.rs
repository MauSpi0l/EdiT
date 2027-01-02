//! E2E fase 4: composición espacial journalada por params
//! (`comp|proyecto|escena/intent/rama:<id>`, ops ESL comp.*) se
//! consume en el consumidor común preview/export: entra en
//! `OpcionesNativas::composiciones` con dirección semántica y
//! rama aplicadas y recibo; sin escena abstiene nombrado.

use std::collections::BTreeMap;
use std::path::PathBuf;

use douno_core::{
    MusicMap, OutputProfile, ParamValue, Project, Rational, SCHEMA,
};
use douno_export::consumir_params;
use douno_linear_render::espacial_fase4::*;

fn proyecto(params: BTreeMap<String, ParamValue>) -> Project {
    Project {
        schema: SCHEMA,
        seed: 7,
        tone: "prueba".into(),
        profile: OutputProfile {
            width: 128,
            height: 72,
            fps: Rational { num: 30, den: 1 },
        },
        music: PathBuf::new(),
        music_map: MusicMap {
            schema: SCHEMA,
            hash: String::new(),
            analyzer: "comp".into(),
            sample_rate: 48_000,
            duration: 96_000,
            bpm: None,
            confidence: 0.0,
            meter_candidate: None,
            beats: vec![],
            energy: vec![],
            sections: vec![],
        },
        assets: vec![],
        tracks: vec![],
        commands: vec![],
        notes: vec![],
        params,
    }
}

fn texto(s: String) -> ParamValue {
    ParamValue::Text { v: s }
}

#[test]
fn comp_escena_direccion_rama_se_consumen_con_recibo() {
    let mut escena = Scene::default();
    escena
        .objects
        .push(Object::new("cubo", prim_box([1.4, 1.4, 1.4])));
    escena.lights.push(Light::Directional {
        dir: V3::new(-0.5, -1., -0.4),
        color: [1., 0.95, 0.9],
        intensity: 2.2,
        shadow: true,
    });
    let comp = ComposicionEspacial {
        nombre: "hero".into(),
        inicio: 0,
        fin: 60,
        opacidad: 0.9,
        escena,
        intent: None,
        memoria: None,
    };
    let mut params = BTreeMap::new();
    params.insert(
        "comp|proyecto|escena:hero".into(),
        texto(serde_json::to_string(&comp).unwrap()),
    );
    params.insert(
        "comp|proyecto|intent:hero".into(),
        texto(
            serde_json::json!({"objetivo":"producto flotando","sujeto":"cubo",
                "mood":"producto","energia":0.6,"profundidad":0.8,
                "duracion_frames":60,"protegidos":[]})
            .to_string(),
        ),
    );
    params.insert(
        "comp|proyecto|rama:hero".into(),
        texto(serde_json::json!({"rama":"v1","ops":["opacidad=0.9"]}).to_string()),
    );
    // intent huérfano: abstiene nombrado, no se inventa escena
    params.insert(
        "comp|proyecto|intent:fantasma".into(),
        texto(serde_json::json!({"objetivo":"x","mood":"cine"}).to_string()),
    );
    let consumo = consumir_params(&proyecto(params));
    assert_eq!(consumo.opciones.composiciones.len(), 1);
    let c = &consumo.opciones.composiciones[0];
    assert_eq!(c.nombre, "hero");
    assert!(c.intent.is_some(), "dirección aplicada guarda intención");
    assert!(
        c.memoria.as_ref().unwrap().verify_chain(),
        "rama en memoria verificable"
    );
    assert!(
        consumo
            .recibo
            .aplicados
            .iter()
            .any(|a| a.contains("dirección semántica aplicada")),
        "{:?}",
        consumo.recibo
    );
    assert!(
        consumo
            .recibo
            .abstenciones
            .iter()
            .any(|a| a.contains("fantasma")),
        "{:?}",
        consumo.recibo
    );
    // y la composición consumida renderiza de verdad sobre lienzo
    let mut pix = vec![
        douno_linear_render::compositor::Pixel {
            rgb: [0.2, 0.1, 0.05],
            a: 1.
        };
        64 * 36
    ];
    let inf = c.aplicar(0, &mut pix, 64, 36).unwrap();
    assert!(inf.triangulos > 0 && inf.hash != 0);
}

#[test]
fn img_pieza_y_web_se_hornean_cuadro_a_cuadro() {
    // SVG animado SMIL: x 0->64 en 2 s. Si el consumidor solo
    // evaluara el fotograma inicial, la capa quedaría constante.
    let svg = "<svg width=\"128\" height=\"72\"><rect id=\"caja\" x=\"0\" y=\"0\" width=\"32\" height=\"36\" fill=\"#00ff00\" opacity=\"0.8\"><animate attributeName=\"x\" from=\"0\" to=\"64\" begin=\"0s\" dur=\"2s\" fill=\"freeze\"/></rect></svg>";
    let mut params = BTreeMap::new();
    params.insert(
        "img|proyecto|pieza:hero".into(),
        texto(
            serde_json::json!({"start":0,"end":60,"fps_num":30,"fps_den":1,
                "codigo":"","svg":svg})
            .to_string(),
        ),
    );
    let consumo = consumir_params(&proyecto(params));
    let capa = consumo
        .opciones
        .capas_motion
        .iter()
        .find(|c| c.id.starts_with("web:pieza:hero"))
        .unwrap_or_else(|| panic!("sin capa img.pieza: {:?}", consumo.recibo));
    let x0 = capa.x.at(0.0);
    let x30 = capa.x.at(30.0);
    assert!(
        (x30 - x0).abs() > 0.05,
        "horneado por cuadro: x0={x0} x30={x30} (frame inicial congelaría)"
    );
}
