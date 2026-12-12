use super::*;
use douno_linear_render::color_program::{GradeNode, KeyValue, Program};
use studio::timeline_effects::{Motion, Opacity};

fn put<T>(keys: &mut Vec<T>, at: u64, frame: impl Fn(&T) -> u64, key: T) {
    match keys.binary_search_by_key(&at, frame) {
        Ok(i) => keys[i] = key,
        Err(i) => keys.insert(i, key),
    }
}
fn serial(nodes: &[GradeNode]) -> bool {
    nodes
        .iter()
        .enumerate()
        .all(|(i, n)| matches!(n,GradeNode::Visual{input,..} if *input==i))
}
fn earlier(nodes: &mut [GradeNode], index: usize) {
    if !serial(nodes) || index == 0 || index >= nodes.len() {
        return;
    }
    nodes.swap(index - 1, index);
    for (i, n) in nodes.iter_mut().enumerate() {
        if let GradeNode::Visual { input, .. } = n {
            *input = i;
        }
    }
}

pub fn panel(
    ui: &mut egui::Ui,
    mut edit: Edit,
    frame: Option<u64>,
    percent: u32,
) -> Option<Action> {
    let Edit::SetColorProgram {
        program: Program::Sdr { nodes, output, .. },
        ..
    } = &mut edit
    else {
        ui.small("Usa los controles HDR");
        return None;
    };
    let linear = serial(nodes) && *output == nodes.len();
    let mut changed = false;
    let mut swap = None;
    let mut bypass = None;
    let has_room = nodes.len() < 32;
    let mut mix = None;
    ui.small("0 · Original. La intensidad inferior define el siguiente punto o mezcla.");
    for (i, node) in nodes.iter_mut().enumerate() {
        ui.group(|ui| {
            match node {
                GradeNode::Visual { input, grade } => {
                    let name = if grade.saturation_ppm == 0 {
                        "Blanco y negro"
                    } else if grade.contrast_ppm != 1000000 {
                        "Contraste"
                    } else if grade.exposure_milli_ev != 0 {
                        "Luz"
                    } else {
                        "Color"
                    };
                    ui.label(format!("{} · {name} desde {}", i + 1, input));
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(linear && i > 0, egui::Button::new("Subir"))
                            .clicked()
                        {
                            swap = Some(i)
                        }
                        if ui
                            .add_enabled(linear && i + 1 < *output, egui::Button::new("Bajar"))
                            .clicked()
                        {
                            swap = Some(i + 1)
                        }
                        if ui.add_enabled(has_room,egui::Button::new("Omitir"))
                            .on_hover_text("Conserva la animación en una mezcla. Usa Restaurar efecto para volver al 100 %.")
                            .clicked(){bypass=Some(i);}
                        if ui
                            .add_enabled(
                                grade.strength_keys.is_empty(),
                                egui::Button::new("Usar intensidad"),
                            )
                            .clicked()
                        {
                            grade.strength_ppm = percent * 10000;
                            changed = true;
                        }
                    });
                    if let Some(at) = frame {
                        ui.horizontal_wrapped(|ui| {
                            let keys = &mut grade.strength_keys;
                            if ui.button("Fijar aquí").clicked() {
                                put(
                                    keys,
                                    at,
                                    |k| k.frame,
                                    KeyValue {
                                        frame: at,
                                        value: (percent * 10000) as i32,
                                    },
                                );
                                changed = true;
                            }
                            if keys.iter().any(|k| k.frame == at)
                                && ui.button("Quitar punto").clicked()
                            {
                                keys.retain(|k| k.frame != at);
                                changed = true;
                            }
                        });
                        ui.small(format!(
                            "{} puntos de intensidad",
                            grade.strength_keys.len()
                        ));
                    }
                }
                GradeNode::Mix { a, b, weight_ppm } => {
                    ui.label(format!(
                        "{} · Mezcla {a} + {b} al {} %",
                        i + 1,
                        *weight_ppm / 10000
                    ));
                    if *weight_ppm==0 && ui.button("Restaurar efecto").clicked(){*weight_ppm=1000000;changed=true;}
                    if ui.button("Usar intensidad").clicked() {
                        *weight_ppm = percent * 10000;
                        changed = true;
                    }
                }
                GradeNode::Grade { input, .. } => {
                    ui.label(format!("{} · Corrección desde {input}", i + 1));
                }
            }
            if i + 1 != *output && ui.button("Mezclar con salida").clicked() {
                mix = Some(i + 1);
            }
        });
    }
    if ui.button("Mezclar con original").clicked() {
        mix = Some(0)
    }
    if let Some(index) = bypass {
        changed = insert_bypass(nodes, output, index);
    }
    if let Some(index) = swap {
        earlier(nodes, index);
        changed = true;
    }
    if let Some(a) = mix {
        if nodes.len() < 32 {
            nodes.push(GradeNode::Mix {
                a,
                b: *output,
                weight_ppm: percent * 10000,
            });
            *output = nodes.len();
            changed = true;
        } else {
            ui.label("Máximo de 32 nodos");
        }
    }
    ui.small(format!("Salida {} · antes de la LUT", output));
    changed.then_some(Action::Edit { ops: vec![edit] })
}
pub fn opacity(ui: &mut egui::Ui, m: &mut Motion, at: u64) {
    ui.small(format!(
        "Opacidad · cuadro local {at} · {} puntos",
        m.opacity_keys.len()
    ));
    ui.horizontal_wrapped(|ui| {
        for (label, smooth) in [("Fijar lineal", false), ("Fijar suave", true)] {
            if ui.button(label).clicked() {
                put(
                    &mut m.opacity_keys,
                    at,
                    |k| k.frame,
                    Opacity {
                        frame: at,
                        value_ppm: m.opacity_ppm,
                        smooth,
                        bezier_ppm: None,
                    },
                );
            }
        }
        if ui.button("Quitar punto").clicked() {
            m.opacity_keys.retain(|k| k.frame != at);
        }
    });
}
#[test]
fn e7_reorder_preserves_topology_and_updates_keys() {
    let mut nodes = vec![
        GradeNode::Visual {
            input: 0,
            grade: Default::default(),
        },
        GradeNode::Visual {
            input: 1,
            grade: Default::default(),
        },
    ];
    if let GradeNode::Visual { grade, .. } = &mut nodes[1] {
        grade.exposure_milli_ev = 300;
    }
    earlier(&mut nodes, 1);
    assert!(serial(&nodes));
    assert!(matches!(&nodes[0],GradeNode::Visual{grade,..} if grade.exposure_milli_ev==300));
    let mut keys: Vec<KeyValue> = vec![];
    for (frame, value) in [(8, 4), (1, 3), (8, 5)] {
        put(&mut keys, frame, |k| k.frame, KeyValue { frame, value });
    }
    assert_eq!(keys.len(), 2);
    assert_eq!(keys[1].value, 5);
    if let GradeNode::Visual { grade, .. } = &mut nodes[0] {
        grade.strength_keys = keys;
    }
    nodes.push(GradeNode::Mix {
        a: 0,
        b: 2,
        weight_ppm: 500000,
    });
    assert!(!serial(&nodes));
    assert!(Program::Sdr {
        nodes,
        output: 3,
        lut_cube: None
    }
    .compile(10)
    .unwrap()
    .valid());
}

// Insert a dry/wet mix immediately after a grade. Preserve keyframes and
// remap every downstream reference including branches and the final output.
fn insert_bypass(nodes: &mut Vec<GradeNode>, output: &mut usize, index: usize) -> bool {
    if nodes.len() >= 32 {
        return false;
    }
    let Some(GradeNode::Visual { input, .. }) = nodes.get(index) else {
        return false;
    };
    let dry = *input;
    let remap = |slot: &mut usize| {
        if *slot > index {
            *slot += 1;
        }
    };
    for node in &mut nodes[index + 1..] {
        match node {
            GradeNode::Visual { input, .. } | GradeNode::Grade { input, .. } => remap(input),
            GradeNode::Mix { a, b, .. } => {
                remap(a);
                remap(b);
            }
        }
    }
    remap(output);
    nodes.insert(
        index + 1,
        GradeNode::Mix {
            a: dry,
            b: index + 1,
            weight_ppm: 0,
        },
    );
    true
}
#[test]
fn e7_bypass_preserves_animation_and_both_branches() {
    let mut grade = douno_linear_render::color_program::VisualGrade::default();
    grade.strength_keys = vec![
        KeyValue {
            frame: 0,
            value: 400000,
        },
        KeyValue {
            frame: 3,
            value: 900000,
        },
    ];
    let original = GradeNode::Visual {
        input: 0,
        grade: Box::new(grade),
    };
    let mut nodes = vec![
        original.clone(),
        GradeNode::Visual {
            input: 1,
            grade: Default::default(),
        },
        GradeNode::Mix {
            a: 1,
            b: 2,
            weight_ppm: 500000,
        },
    ];
    let mut output = 3;
    assert!(insert_bypass(&mut nodes, &mut output, 0));
    assert_eq!(output, 4);
    assert_eq!(nodes[0], original);
    assert!(matches!(nodes[3], GradeNode::Mix { a: 2, b: 3, .. }));
    assert!(Program::Sdr {
        nodes,
        output,
        lut_cube: None
    }
    .compile(5)
    .unwrap()
    .valid());
}
