//! Una captura SDR explícita de una composición web se convierte en
//! relieve editable. No infiere el dorso ni ejecuta código de la página.
use crate::{panel, panel3d};
use douno_linear_render::scene3d::*;
use douno_nucleos::foto3d::{Foto, ParametrosFoto3d, foto_a_malla};

pub fn desde_html(
    c: &panel::ComposicionHtmlPanel,
    frame: u64,
    duracion: u64,
) -> crate::Result<panel3d::PiezaEscena3d> {
    let comp = panel::compilar_html_panel(c)?;
    if frame >= comp.duracion_frames || !(1..=3600).contains(&duracion) {
        return Err("Cuadro o duración fuera de rango".into());
    }
    let scale = 256.0 / comp.ancho.max(comp.alto) as f64;
    let w = (scale * comp.ancho as f64).round() as u32;
    let h = (scale * comp.alto as f64).round() as u32;
    if w < 2 || h < 2 {
        return Err("Proporciones incompatibles con la malla de relieve".into());
    }
    let pixels = comp.componer(frame, w as usize, h as usize, [0., 0., 0., 1.]);
    let mut rgb = Vec::with_capacity(pixels.len());
    for [r, g, b, _] in pixels {
        if [r, g, b]
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err("El relieve SDR requiere una composición sin valores HDR".into());
        }
        rgb.push(
            [r, g, b].map(|v| {
                (douno_motion_graphics::render_rgb::lineal_a_srgb(v) * 255.).round() as u8
            }),
        );
    }
    let foto = Foto::nueva(w, h, rgb).map_err(|e| e.motivo)?;
    desde_foto(&foto, c.start, duracion)
}

pub fn desde_foto(f: &Foto, start: u64, duracion: u64) -> crate::Result<panel3d::PiezaEscena3d> {
    if !(2..=512).contains(&f.ancho)
        || !(2..=512).contains(&f.alto)
        || f.pixeles.len() != (f.ancho * f.alto) as usize
    {
        return Err("Relieve requiere una imagen RGB válida de hasta 512 px por lado".into());
    }
    let end = start.checked_add(duracion).ok_or("Intervalo inválido")?;
    let m = foto_a_malla(
        f,
        &ParametrosFoto3d {
            paso: f.ancho.max(f.alto).div_ceil(32),
            ..Default::default()
        },
    )
    .map_err(|e| e.motivo)?;
    let rgba: Vec<u8> = f
        .pixeles
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect();
    let mut tex = TexturaImagen::desde_rgba("Relieve SDR", f.ancho, f.alto, &rgba)?;
    tex.envoltura_s = EnvolturaTextura::Borde;
    tex.envoltura_t = EnvolturaTextura::Borde;
    let aspect = f.ancho as f64 / f.alto as f64;
    let geometria = Geometria::Malla {
        normales: m.normales().into_iter().map(|v| v.map(f64::from)).collect(),
        uv: m
            .vertices
            .iter()
            .map(|p| [p[0] as f64 / aspect + 0.5, 0.5 - p[1] as f64])
            .collect(),
        posiciones: m.vertices.into_iter().map(|v| v.map(f64::from)).collect(),
        indices: m.indices,
    };
    let objeto = Objeto {
        id: "relieve".into(),
        nombre: "Relieve estimado".into(),
        padre: None,
        geometria: Some(geometria),
        material: Material {
            base: [1.; 3],
            textura: Some(tex),
            doble_cara: true,
            ..Default::default()
        },
        transform: Default::default(),
        claves: vec![],
        visible: true,
        proyecta_sombra: true,
        recibe_sombra: true,
    };
    let luz = Luz {
        id: "ambiente".into(),
        tipo: LuzTipo::Ambiente {
            color: [1.; 3],
            intensidad: 1.,
        },
        claves: vec![],
        claves_intensidad: vec![],
    };
    let escena = Escena {
        end: duracion,
        objetos: vec![objeto],
        luces: vec![luz],
        ..Default::default()
    };
    let pieza = panel3d::PiezaEscena3d {
        start,
        end,
        escena,
        expresiones: vec![],
    };
    panel3d::validar_pieza(&pieza)?;
    Ok(pieza)
}

#[test]
fn relieve_con_textura_renderiza() -> crate::Result<()> {
    let foto = Foto::desde_fn(64, 64, |x, y| {
        if (12..52).contains(&x) && (12..52).contains(&y) {
            [255, 100, 25]
        } else {
            [0; 3]
        }
    });
    let pieza = desde_foto(&foto, 0, 30)?;
    let _op = panel3d::op_escena3d("relieve-test", &pieza)?;
    let (p, _, _) = pieza.escena.render(0, 64, 64, &|| false)?;
    assert!(p.iter().any(|p| p.a > 0. && p.rgb[0] > 0.));
    Ok(())
}

#[test]
fn html_a_relieve_con_luz_del_grafo() -> crate::Result<()> {
    use crate::{commands::Edit, conexiones::*};
    let c=panel::ComposicionHtmlPanel{start:0,ancho:128,alto:128,fps:30,duracion_s:1.,
        html:r##"<div data-composition-id="logo" data-width="128" data-height="128" data-fps="30" data-duration="1"><div style="position:absolute;left:20px;top:20px;width:88px;height:88px;background:#cc3311;"></div></div>"##.into()};
    let pieza = desde_html(&c, 0, 30)?;
    let Edit::SetPrimitive { registro: r } = panel3d::op_escena3d("web-logo", &pieza)? else {
        panic!()
    };
    let mut d = Documento::from(&grafo_canonico());
    d.modular_luces = true;
    let Edit::SetPrimitive { registro: g } = d.editar()? else {
        panic!()
    };
    let escenas = panel3d::escenas_de_registros(&[r, g], 30)?;
    let render = |e: &Escena| -> crate::Result<f32> {
        let (p, _, _) = e.render(0, 64, 64, &|| false)?;
        Ok(p.iter().map(|v| v.rgb[0]).sum())
    };
    let original = render(&pieza.escena)?;
    assert!(original > 0. && (render(&escenas[0])? - original).abs() > 0.001);
    Ok(())
}
