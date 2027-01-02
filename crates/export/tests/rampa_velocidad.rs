//! Aceptación apartados 2/9: rampa de velocidad con curva
//! (`speed_ramp`) journalada con undo exacto, consumida por el
//! export (retime τ multi-clave) y por el visor con el mismo
//! muestreo (preview=export). Sin fingir interpolación: el
//! muestreo es el τ exacto del motor; la interpolación óptica
//! sigue siendo la ruta derivada declarada de `retime_edit`.
use douno_core::*;
use douno_export::consumidor::{consumir_params, muestra_visor, rampa_clip};

fn proyecto() -> Project {
    let map = ClipMap {
        schema: SCHEMA,
        hash: "asset".into(),
        analyzer: "fixture".into(),
        duration: SR * 20,
        motion: vec![],
        scene_candidates: vec![],
        voice_candidates: vec![],
        has_audio: true,
    };
    Project {
        schema: SCHEMA,
        seed: 42,
        tone: "test".into(),
        profile: OutputProfile { width: 320, height: 180, fps: Rational { num: 30, den: 1 } },
        music: "music.wav".into(),
        music_map: MusicMap {
            schema: SCHEMA, hash: "music".into(), analyzer: "test".into(), sample_rate: SR,
            duration: SR * 3, bpm: None, confidence: 0., meter_candidate: None,
            beats: vec![], energy: vec![], sections: vec![],
        },
        assets: vec![Asset { id: "asset".into(), path: "clip.y4m".into(), map }],
        tracks: vec![Track {
            id: 1,
            kind: TrackKind::Video,
            clips: vec![Clip {
                id: 1, asset_id: "asset".into(), start_frame: 0, frames: 90,
                source_start: SR, locked: false,
            }],
        }],
        commands: vec![],
        notes: vec![],
        params: Default::default(),
    }
}

fn set_ramp(v: Vec<f64>) -> Command {
    Command::SetParam {
        domain: "timeline".into(),
        target: "clip:1".into(),
        name: "speed_ramp".into(),
        value: Some(ParamValue::Nums { v }),
    }
}

#[test]
fn curva_journalada_consumida_en_export_y_visor_con_undo() {
    let mut h = douno_timeline::History::new(proyecto());
    // 0..30 a 0.5x, acelera a 2x en 60, sigue 2x: τ(30)=15f, τ(60)=52.5f
    h.edit(set_ramp(vec![0.0, 0.5, 30.0, 0.5, 60.0, 2.0])).unwrap();
    let p = &h.project;
    let ramp = rampa_clip(p, 1).unwrap().unwrap();
    assert_eq!(ramp.keys.len(), 3);
    // Export: un retime multi-clave en el inicio del segmento.
    let consumo = consumir_params(p);
    assert_eq!(consumo.opciones.retimes.len(), 1);
    assert_eq!(consumo.opciones.retimes[0].inicio, 0);
    assert_eq!(consumo.opciones.retimes[0].ramp.keys.len(), 3);
    assert!(
        consumo.recibo.aplicados.iter().any(|a| a.contains("speed_ramp")),
        "{:?}",
        consumo.recibo
    );
    // Visor: mismo τ. 30fps => 1600 muestras/frame fuente.
    let clip = &p.tracks[0].clips[0];
    assert_eq!(muestra_visor(p, clip, 0).unwrap(), SR);
    assert_eq!(muestra_visor(p, clip, 30).unwrap(), SR + 15 * 1600);
    // τ(60) = 15 + integral lineal 0.5->2 en 30f = 15+37.5 = 52.5f
    assert_eq!(muestra_visor(p, clip, 60).unwrap(), SR + 52 * 1600 + 800);
    // Undo exacto: sin rampa, muestreo lineal.
    assert!(h.undo());
    assert!(rampa_clip(&h.project, 1).unwrap().is_none());
    let clip = &h.project.tracks[0].clips[0];
    assert_eq!(muestra_visor(&h.project, clip, 30).unwrap(), SR + 30 * 1600);
    assert!(h.redo());
    assert!(rampa_clip(&h.project, 1).unwrap().is_some());
}

#[test]
fn curva_invalida_o_en_conflicto_abstiene_nombrada() {
    let mut p = proyecto();
    // Primera clave no en 0.
    douno_timeline::apply(&mut p, set_ramp(vec![10.0, 1.0])).unwrap();
    assert!(rampa_clip(&p, 1).unwrap_err().contains("speed_ramp"));
    let consumo = consumir_params(&p);
    assert!(consumo.opciones.retimes.is_empty());
    assert!(
        consumo.recibo.abstenciones.iter().any(|a| a.contains("speed_ramp")),
        "{:?}",
        consumo.recibo
    );
    // speed + speed_ramp: conflicto nombrado, ningún retime.
    let mut p = proyecto();
    douno_timeline::apply_batch(
        &mut p,
        &[
            Command::SetParam {
                domain: "timeline".into(),
                target: "clip:1".into(),
                name: "speed".into(),
                value: Some(ParamValue::Num { v: 2.0 }),
            },
            set_ramp(vec![0.0, 0.5, 30.0, 2.0]),
        ],
    )
    .unwrap();
    assert!(rampa_clip(&p, 1).unwrap_err().contains("coexisten"));
    let consumo = consumir_params(&p);
    assert!(consumo.opciones.retimes.is_empty());
    assert_eq!(
        consumo.recibo.abstenciones.iter().filter(|a| a.contains("coexisten")).count(),
        2
    );
    // Freeze (0) y reversa (-1) son curva válida τ.
    let mut p = proyecto();
    douno_timeline::apply(&mut p, set_ramp(vec![0.0, 0.0, 30.0, -1.0])).unwrap();
    let clip = &p.tracks[0].clips[0];
    // τ(15): media -0.25x en 15f = -3.75f fuente
    assert_eq!(muestra_visor(&p, clip, 15).unwrap(), SR - 6000);
}

#[test]
fn speed_y_velocidad_en_conflicto_y_mismo_inicio_distinto_abstienen() {
    let set = |id: u64, name: &str, v: f64| Command::SetParam {
        domain: "timeline".into(),
        target: format!("clip:{id}"),
        name: name.into(),
        value: Some(ParamValue::Num { v }),
    };
    // speed + velocidad: ninguna se elige en silencio.
    let mut p = proyecto();
    douno_timeline::apply_batch(&mut p, &[set(1, "speed", 2.0), set(1, "velocidad", 0.5)]).unwrap();
    assert!(rampa_clip(&p, 1).unwrap_err().contains("coexisten"));
    assert!(consumir_params(&p).opciones.retimes.is_empty());
    // Dos clips con el mismo inicio y rampas distintas: el motor
    // casa por inicio; la segunda abstiene nombrada, no ok falso.
    let mut p = proyecto();
    douno_timeline::apply_batch(
        &mut p,
        &[
            Command::AddTrack { id: 2, kind: TrackKind::Video },
            Command::Insert {
                track: 2,
                clip: Clip {
                    id: 2, asset_id: "asset".into(), start_frame: 0, frames: 90,
                    source_start: SR, locked: false,
                },
            },
            set(1, "speed", 2.0),
            set(2, "speed", 0.5),
        ],
    )
    .unwrap();
    let consumo = consumir_params(&p);
    assert_eq!(consumo.opciones.retimes.len(), 1);
    assert!(
        consumo.recibo.abstenciones.iter().any(|a| a.contains("mismo inicio")),
        "{:?}",
        consumo.recibo
    );
}
