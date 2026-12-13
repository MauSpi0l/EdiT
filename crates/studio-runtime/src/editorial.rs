//! FilmCraft split_track_item (MIT, third_party/filmcraft/LICENSE-MIT),
//! adapted to V2 frame boundaries and the existing linked sample-accurate split.
use crate::{commands::Edit, migration::Document};
use douno_core::project_v2::Role;

/// A track with a gap or a cut exactly at the cursor contributes no command.
/// Do not silently skip locked groups. The journal rejects the entire plan.
pub fn cut_all(doc: &Document, frame: i64, revision: u64) -> Vec<Edit> {
    cut_targeted(doc,frame,revision,None)
}
/// None means all video tracks; Some(empty) intentionally means none.
pub fn cut_targeted(doc:&Document,frame:i64,revision:u64,targets:Option<&std::collections::BTreeSet<String>>)->Vec<Edit>{
    doc.sequence
        .tracks
        .iter()
        .filter(|track| track.role == Role::Video && targets.is_none_or(|set|set.contains(&track.id)))
        .filter_map(|track| {
            track
                .items
                .iter()
                .find(|i| i.timeline.start.ticks < frame && frame < i.timeline.end_exclusive.ticks)
        })
        .enumerate()
        .map(|(index, clip)| Edit::SplitVideo {
            id: clip.id.clone(),
            at_frame: frame,
            new_id: format!("v:all-{revision}-{frame}-{index}"),
        })
        .collect()
}

/// Batch exception limited to independent clips at one cursor position.
pub(crate) fn parallel_cut(ops: &[Edit]) -> bool {
    let Some(Edit::SplitVideo { at_frame, .. }) = ops.first() else {
        return false;
    };
    let mut ids = std::collections::HashSet::new();
    ops.iter().all(|op| {
        matches!(op, Edit::SplitVideo { id, at_frame: f, .. }
        if f == at_frame && ids.insert(id))
    })
}

pub fn audio_range(doc: &Document, start: u64, end: u64) -> crate::Result<(u64, u64)> {
    if start >= end || end > doc.sequence.frames as u64 {
        return Err("Intervalo de audio fuera de la secuencia".into());
    }
    let clock = crate::timebase::Clock::new(doc.sequence.profile.fps)?;
    Ok((clock.boundary(start)?, clock.span(start, end)?))
}

use crate::{
    commands::{Action, Request},
    err, Result,
};
use douno_linear_render::color_program::{GradeNode, Program, VisualGrade};
use douno_linear_render::raster_mask::TemporalMask;

#[derive(Clone, Copy)]
pub enum LookStep {
    Monochrome,
    Contrast,
    Light,
    Muted,
}

/// Extend the current output, preserving all branches, animation and the final LUT.
pub fn append_step(doc: &Document, id: &str, step: LookStep, percent: u32) -> Result<Edit> {
    if !(1..=100).contains(&percent) {
        return Err(err("Intensidad fuera de rango"));
    }
    let clip = doc
        .sequence
        .tracks
        .iter()
        .filter(|t| t.role == Role::Video)
        .flat_map(|t| &t.items)
        .find(|i| i.id == id)
        .ok_or("Clip inexistente")?;
    let douno_core::project_v2::Source::Media(source) = &clip.source else {
        return Err(err("Se requiere video"));
    };
    if clip.locked {
        return Err(err("Clip bloqueado"));
    }
    let mut program = match doc.effects.get(&format!("color:{id}")) {
        None => Program::Sdr {
            nodes: vec![],
            output: 0,
            lut_cube: None,
        },
        Some(fx) => match serde_json::from_value::<Edit>(fx.parameters.clone())? {
            Edit::SetColorProgram {
                id: owner,
                source_sha256,
                program,
            } if owner == id && source_sha256 == *source => program,
            _ => return Err(err("El color pertenece a otra fuente")),
        },
    };
    let Program::Sdr { nodes, output, .. } = &mut program else {
        return Err(err("Usa el panel HDR para este programa"));
    };
    if nodes.len() >= 32 {
        return Err(err("La cadena ya tiene 32 nodos"));
    }
    let mut grade = VisualGrade::default();
    grade.strength_ppm = percent * 10000;
    match step {
        LookStep::Monochrome => grade.saturation_ppm = 0,
        LookStep::Contrast => grade.contrast_ppm = 1250000,
        LookStep::Light => grade.exposure_milli_ev = 500,
        LookStep::Muted => grade.saturation_ppm = 700000,
    }
    nodes.push(GradeNode::Visual {
        input: *output,
        grade: Box::new(grade),
    });
    *output = nodes.len();
    Ok(Edit::SetColorProgram {
        id: id.into(),
        source_sha256: source.clone(),
        program,
    })
}

/// Optional source-space review. Measure alpha-weighted centroid displacement in
/// normalized frame coordinates and area changes without altering the mask.
pub fn spatial_review(
    mask: &TemporalMask,
    max_step_percent: u32,
    max_area_ratio: u32,
) -> Result<()> {
    if !mask.valid()
        || !(1..=142).contains(&max_step_percent)
        || !(1..=100).contains(&max_area_ratio)
    {
        return Err(err("Máscara o límites de seguimiento inválidos"));
    }
    let mut last: Option<(f64, f64, f64)> = None;
    for (frame, m) in mask.frames.iter().enumerate() {
        let (mut mass, mut x, mut y) = (0., 0., 0.);
        for (i, a) in m
            .decode()
            .ok_or("Máscara inválida")?
            .into_iter()
            .enumerate()
        {
            mass += f64::from(a);
            x += f64::from(a) * (i % m.width) as f64;
            y += f64::from(a) * (i / m.width) as f64;
        }
        if mass == 0. {
            return Err(err(format!("Sin objeto en el cuadro local {frame}")));
        }
        x /= mass * m.width as f64;
        y /= mass * m.height as f64;
        if let Some((px, py, area)) = last {
            if (x - px).hypot(y - py) * 100. > f64::from(max_step_percent) + 1e-9 {
                return Err(err(format!("Salto de posición en el cuadro local {frame}")));
            }
            if mass.max(area) > mass.min(area) * f64::from(max_area_ratio) {
                return Err(err(format!("Cambio de área en el cuadro local {frame}")));
            }
        }
        last = Some((x, y, mass));
    }
    Ok(())
}

pub fn reviewed_mask(
    req: Request,
    id: &str,
    revision: u64,
    step: u32,
    ratio: u32,
) -> Result<Action> {
    if req.expected_revision != revision {
        return Err(err("Seguimiento de otra revisión"));
    }
    if let Action::Edit { ops } = &req.change {
        if let [Edit::SetTemporalMask {
            id: owner, mask, ..
        }] = ops.as_slice()
        {
            if owner == id {
                spatial_review(mask, step, ratio)?;
                return Ok(req.change);
            }
        }
    }
    Err(err(
        "Se requiere una única máscara temporal del clip seleccionado",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use douno_linear_render::raster_mask::from_alpha16;
    #[test]
    fn review_is_bound_to_revision_clip_and_action() {
        let mut req = Request {
            expected_revision: 3,
            request_id: "mask".into(),
            change: Action::Edit {
                ops: vec![Edit::SetTemporalMask {
                    id: "selected".into(),
                    source_sha256: "f".repeat(64),
                    source_start: 0,
                    track_id: 1,
                    association: "candidate".into(),
                    evidence_sha256: "a".repeat(64),
                    mask: TemporalMask {
                        frames: vec![from_alpha16(3, 3, &[65535; 9]).unwrap()],
                    },
                }],
            },
        };
        assert!(reviewed_mask(req.clone(), "selected", 3, 15, 2).is_ok());
        assert!(reviewed_mask(req.clone(), "selected", 4, 15, 2).is_err());
        assert!(reviewed_mask(req.clone(), "other", 3, 15, 2).is_err());
        req.change = Action::Undo;
        assert!(reviewed_mask(req, "selected", 3, 15, 2).is_err());
    }
    #[test]
    fn position_area_and_loss_are_independent() {
        let make = |indices: &[usize]| {
            let mut pixels = [0u16; 100];
            for &i in indices {
                pixels[i] = 65535;
            }
            from_alpha16(10, 10, &pixels).unwrap()
        };
        let test = |next: &[usize]| {
            spatial_review(
                &TemporalMask {
                    frames: vec![make(&[44]), make(next)],
                },
                10,
                2,
            )
        };
        assert!(test(&[45]).is_ok());
        assert!(test(&[49]).unwrap_err().to_string().contains("posición"));
        assert!(test(&[43, 44, 45])
            .unwrap_err()
            .to_string()
            .contains("área"));
        assert!(test(&[]).unwrap_err().to_string().contains("Sin objeto"));
    }
}

/// Only clip-invariant authoring controls may follow an edit without retiming.
/// A new VisualGrade field must keep its default until explicitly reviewed.
pub(crate) fn static_steps(
    doc: &Document,
    clip: &douno_core::project_v2::Item,
    target: &str,
) -> Result<Vec<Edit>> {
    let mut result = Vec::new();
    for key in &clip.effects {
        let fx = doc.effects.get(key).ok_or("Falta el efecto del clip")?;
        if fx.owner != clip.id {
            return Err(err("Propietario de efecto inválido"));
        }
        let mut op = serde_json::from_value::<Edit>(fx.parameters.clone())?;
        let (id, sha) = match &mut op {
            Edit::SetMotion {
                id,
                source_sha256,
                motion,
            } if motion.opacity_keys.is_empty()&&motion.channels.is_empty()&&motion.stabilization.is_none()&&motion.paths.iter().all(|p|p.points.len()==1) => (id, source_sha256),
            Edit::SetColorProgram {
                id,
                source_sha256,
                program: Program::Sdr { nodes, .. },
            } if nodes.iter().all(|n| match n {
                GradeNode::Mix { .. } => true,
                GradeNode::Visual { grade, .. } => {
                    **grade
                        == VisualGrade {
                            exposure_milli_ev: grade.exposure_milli_ev,
                            saturation_ppm: grade.saturation_ppm,
                            contrast_ppm: grade.contrast_ppm,
                            strength_ppm: grade.strength_ppm,
                            ..Default::default()
                        }
                }
                _ => false,
            }) =>
            {
                (id, source_sha256)
            }
            _ => {
                return Err(err(
                    "El efecto requiere adaptar sus tiempos antes de cortar o recortar",
                ))
            }
        };
        if *id != clip.id
            || !matches!(&clip.source,douno_core::project_v2::Source::Media(s) if s==sha)
        {
            return Err(err("El efecto no corresponde a esta fuente"));
        }
        *id = target.into();
        result.push(op);
    }
    Ok(result)
}
