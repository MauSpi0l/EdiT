//! E8. Use the source raster for picking, independent of letterboxing or upper layers.
use super::*;
use douno_linear_render::{
    color_program::{Center, GradeNode, Program, Region},
    tracking::locate,
};
pub struct Seed {
    pub item: String,
    pub revision: u64,
    pub digest: String,
    pub frame: usize,
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}
pub fn pick(j: &Path, item: String, frame: usize, r: &Runner) -> Result<Seed> {
    let (s, _, w, h, ppm) = sequence::mask_source(j, &item, frame as u64, r)?;
    let header = format!("P6\n{w} {h}\n255\n");
    let rgb = ppm
        .strip_prefix(header.as_bytes())
        .ok_or("Invalid source image")?
        .to_vec();
    if w.min(h) < 16 || w.max(h) > 192 || rgb.len() != w * h * 3 {
        return Err(err("Tamaño de fuente no admitido"));
    }
    Ok(Seed {
        item,
        revision: s.revision,
        digest: s.document_sha256,
        frame,
        w,
        h,
        rgb,
    })
}
fn follow(
    gray: &[u8],
    w: usize,
    h: usize,
    start: usize,
    point: [usize; 2],
    jump: u32,
    r: &Runner,
) -> Result<Vec<Center>> {
    let n = w * h;
    let count = gray.len() / n;
    if count == 0
        || count > 120
        || start >= count
        || gray.len() != count * n
        || !(1..=142).contains(&jump)
    {
        return Err(err("Rango de seguimiento inválido"));
    }
    let image = |i: usize| &gray[i * n..(i + 1) * n];
    let mut positions = vec![point; count];
    let radius = 5;
    if point[0] < radius || point[1] < radius || point[0] >= w - radius || point[1] >= h - radius {
        return Err(err("Elige un punto más alejado del borde"));
    }
    for (a, b) in ((start + 1)..count)
        .map(|i| (i - 1, i))
        .chain((0..start).rev().map(|i| (i + 1, i)))
    {
        r.check()?;
        let [x, y] = positions[a];
        let hit = locate(image(a), image(b), w, h, x, y, radius, 12)?;
        let back = locate(image(b), image(a), w, h, hit.x, hit.y, radius, 12)?;
        let step = (x.abs_diff(hit.x) as f64 / w as f64).hypot(y.abs_diff(hit.y) as f64 / h as f64);
        if !hit.accepted
            || !back.accepted
            || x.abs_diff(back.x) > 1
            || y.abs_diff(back.y) > 1
            || step * 100. > jump as f64
        {
            return Err(err(format!("Seguimiento incierto en el cuadro local {b}. Prueba otro detalle o divide la toma.")));
        }
        positions[b] = [hit.x, hit.y];
    }
    Ok(positions
        .into_iter()
        .enumerate()
        .map(|(i, [x, y])| Center {
            frame: i as u64,
            center_ppm: [
                ((2 * x + 1) * 500000 / w) as u32,
                ((2 * y + 1) * 500000 / h) as u32,
            ],
        })
        .collect())
}
pub fn proposal(
    j: &Path,
    seed: &Seed,
    point: [usize; 2],
    jump: u32,
    size: u32,
    r: &Runner,
) -> Result<commands::Request> {
    let v = commands::view(j)?;
    if v.status.revision != seed.revision
        || v.status.document_sha256 != seed.digest
        || !(5..=80).contains(&size)
    {
        return Err(err("Vuelve a abrir la fuente"));
    }
    let (m, bytes) = collect(j, &seed.item, r)?;
    if m.document_sha256 != seed.digest
        || m.revision != seed.revision
        || m.width != seed.w
        || m.height != seed.h
        || m.raster_sha256.get(seed.frame) != Some(&format!("{:x}", Sha256::digest(&seed.rgb)))
    {
        return Err(err("Cambió la fuente"));
    }
    let gray: Vec<_> = bytes
        .chunks_exact(3)
        .map(|c| ((54 * c[0] as u32 + 183 * c[1] as u32 + 19 * c[2] as u32) >> 8) as u8)
        .collect();
    let centers = follow(&gray, m.width, m.height, seed.frame, point, jump, r)?;
    let mut op = editorial::append_step(&v.document, &seed.item, editorial::LookStep::Light, 100)?;
    let commands::Edit::SetColorProgram {
        program: Program::Sdr { nodes, .. },
        ..
    } = &mut op
    else {
        return Err(err("Se requiere SDR"));
    };
    let Some(GradeNode::Visual { grade, .. }) = nodes.last_mut() else {
        return Err(err("Nodo incompatible"));
    };
    grade.region = Some(Region {
        center_ppm: centers[0].center_ppm,
        size_ppm: [size * 10000; 2],
        feather_ppm: 250000,
        ellipse: true,
        centers,
    });
    let request = commands::Request {
        expected_revision: seed.revision,
        request_id: format!("follow:{}", key(&(seed.revision, &op))?),
        change: commands::Action::Edit { ops: vec![op] },
    };
    commands::preview(j, &request)?;
    Ok(request)
}
#[test]
fn e8_forward_reverse_loss_and_jump() {
    let mut data = vec![0; 64 * 48 * 3];
    for t in 0..3 {
        for y in 15..26 {
            for x in 15..26 {
                data[t * 64 * 48 + (y + t) * 64 + x + 2 * t] =
                    ((x * 67 + y * 103 + x * y * 29) % 251) as u8;
            }
        }
    }
    let run = |data: &[u8], j| follow(data, 64, 48, 1, [22, 21], j, &Runner::default());
    let path = run(&data, 15).unwrap();
    assert_eq!(path[0].center_ppm[0], 320312);
    assert_eq!(path[2].center_ppm[0], 382812);
    assert!(run(&data, 1).is_err());
    data[2 * 64 * 48..].fill(0);
    assert!(run(&data, 15).is_err());
}
