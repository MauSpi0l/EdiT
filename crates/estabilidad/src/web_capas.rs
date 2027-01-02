//! Web→capas Motion compartido: la conversión de la IR web
//! ([`crate::web_ir`]) a capas del motor Motion vive aquí, junto a
//! su IR, para que studio (pieza journalada) y el consumidor
//! preview/export de la IR creativa ejecuten la misma conversión
//! sin duplicarla. Antes vivía solo en studio y export no podía
//! consumir un documento web.

use douno_motion_graphics as motion;

/// SVG/HTML declarativo → capas motion reales, evaluado en el
/// fotograma racional pedido por el motor web DOM/SVG→IR propio
/// (sin navegador). Devuelve las capas y las abstenciones nombradas
/// (del parseo y de la conversión): nada se pierde en silencio.
pub fn web_a_capas(
    fuente: &str,
    fotograma: u64,
    tasa_num: u32,
    tasa_den: u32,
    inicio: u64,
    fin: u64,
) -> Result<(Vec<motion::Layer>, Vec<String>), String> {
    if inicio >= fin || tasa_num == 0 || tasa_den == 0 {
        return Err("web→capas: rango o tasa inválidos".into());
    }
    let documento = crate::web_ir::parsear_documento(fuente)
        .map_err(|a| format!("web {}: {}", a.codigo, a.motivo))?;
    capas_de_documento(&documento, fotograma, tasa_num, tasa_den, inicio, fin)
}

/// Capas de un fotograma de un documento ya parseado (el parseo
/// no se repite por cuadro: ver `web_a_capas_rango`).
fn capas_de_documento(
    documento: &crate::web_ir::DocumentoIr,
    fotograma: u64,
    tasa_num: u32,
    tasa_den: u32,
    inicio: u64,
    fin: u64,
) -> Result<(Vec<motion::Layer>, Vec<String>), String> {
    let mut abstenciones: Vec<String> = documento
        .abstenciones
        .iter()
        .map(|a| format!("{}: {}", a.codigo, a.motivo))
        .collect();
    let cuadro = documento.evaluar_fotograma(fotograma, tasa_num as u64, tasa_den as u64);
    if cuadro.ancho <= 0.0 || cuadro.alto <= 0.0 {
        return Err("web→capas: lienzo sin tamaño".into());
    }
    use crate::web_ir::PrimitivaIr;
    let mut capas = Vec::new();
    for (i, primitiva) in cuadro.primitivas.iter().enumerate() {
        let id = format!("web:{i}");
        let capa = match primitiva {
            PrimitivaIr::Poligono {
                puntos,
                relleno,
                opacidad,
                ..
            } => capa_poligono(&id, puntos, *relleno, *opacidad, &cuadro, inicio, fin),
            PrimitivaIr::Ruta {
                segmentos,
                relleno,
                trazo,
                grosor_trazo,
                opacidad,
                ..
            } => {
                let puntos = aplanar_ruta(segmentos);
                if relleno.is_some() {
                    capa_poligono(&id, &puntos, *relleno, *opacidad, &cuadro, inicio, fin)
                } else if trazo.is_some() {
                    capa_trazo(
                        &id,
                        &puntos,
                        *trazo,
                        *grosor_trazo,
                        *opacidad,
                        &cuadro,
                        inicio,
                        fin,
                    )
                } else {
                    None
                }
            }
            PrimitivaIr::Elipse {
                centro,
                rx,
                ry,
                relleno,
                opacidad,
                ..
            } => relleno.map(|c| motion::Layer {
                id: id.clone(),
                start: inicio,
                end: fin,
                shape: motion::Shape::Ellipse,
                paint: motion::Paint::Solid {
                    rgb: [c.r, c.g, c.b],
                },
                x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
                y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
                width: motion::Scalar::Constant(2.0 * rx / cuadro.alto),
                height: motion::Scalar::Constant(2.0 * ry / cuadro.alto),
                rotation: motion::Scalar::Constant(0.),
                opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                blend: motion::Blend::Normal,
            }),
            PrimitivaIr::Linea {
                desde,
                hasta,
                trazo,
                grosor_trazo,
                opacidad,
                ..
            } => trazo.map(|c| {
                let dx = hasta[0] - desde[0];
                let dy = hasta[1] - desde[1];
                motion::Layer {
                    id: id.clone(),
                    start: inicio,
                    end: fin,
                    shape: motion::Shape::Line {
                        width: (grosor_trazo / cuadro.alto).clamp(0.001, 1.0),
                    },
                    paint: motion::Paint::Solid {
                        rgb: [c.r, c.g, c.b],
                    },
                    x: motion::Scalar::Constant(
                        ((desde[0] + hasta[0]) / 2.0 - cuadro.ancho / 2.0) / cuadro.alto,
                    ),
                    y: motion::Scalar::Constant(
                        ((desde[1] + hasta[1]) / 2.0 - cuadro.alto / 2.0) / cuadro.alto,
                    ),
                    width: motion::Scalar::Constant((dx * dx + dy * dy).sqrt() / cuadro.alto),
                    height: motion::Scalar::Constant(
                        (grosor_trazo / cuadro.alto).clamp(0.001, 1.0),
                    ),
                    rotation: motion::Scalar::Constant(dy.atan2(dx).to_degrees()),
                    opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                    blend: motion::Blend::Normal,
                }
            }),
            PrimitivaIr::Texto { contenido, .. } => {
                abstenciones.push(format!(
                    "TEXTO_SIN_GLIFO_EN_RUTA_WEB: «{contenido}» entra por composición HTML o anuncio, no por la IR SVG"
                ));
                None
            }
        };
        match capa {
            Some(capa) => capas.push(capa),
            None => {
                if !matches!(primitiva, PrimitivaIr::Texto { .. }) {
                    abstenciones.push(format!(
                        "PRIMITIVA_SIN_RELLENO_NI_TRAZO: primitiva {i} no compone"
                    ));
                }
            }
        }
    }
    if let Err(e) = (motion::Scene {
        layers: capas.clone(),
        ..Default::default()
    })
    .validate()
    {
        return Err(format!("{e} en fotograma {fotograma}: {:?}", capas.first()));
    }
    Ok((capas, abstenciones))
}

/// Horneado web único por rango (I-06): parsea UNA vez, evalúa
/// fotograma a fotograma en `[inicio, fin)` con el reloj racional
/// (`fotograma = f + offset`) y hornea claves x/y/ancho/alto/
/// rotación/opacidad relativas a `inicio` (semántica Motion). Lo
/// usan `web.compile`, el nodo IR `DocumentoWeb` y la pieza
/// journalada: misma semántica, sin congelar en el fotograma 0 ni
/// re-parsear por cuadro. Abstenciones deduplicadas.
pub fn web_a_capas_rango(
    fuente: &str,
    inicio: u64,
    fin: u64,
    tasa_num: u32,
    tasa_den: u32,
    offset: i64,
) -> Result<(Vec<motion::Layer>, Vec<String>), String> {
    if inicio >= fin || tasa_num == 0 || tasa_den == 0 {
        return Err("web→capas: rango o tasa inválidos".into());
    }
    if fin - inicio > 4096 {
        return Err(format!(
            "web→capas: rango de {} cuadros supera el presupuesto de horneado 4096",
            fin - inicio
        ));
    }
    let documento = crate::web_ir::parsear_documento(fuente)
        .map_err(|a| format!("web {}: {}", a.codigo, a.motivo))?;
    let mut abstenciones: Vec<String> = Vec::new();
    let mut muestras: Vec<Vec<motion::Layer>> = Vec::with_capacity((fin - inicio) as usize);
    for f in inicio..fin {
        let fotograma = (f as i64 + offset).max(0) as u64;
        let (capas, abs) =
            capas_de_documento(&documento, fotograma, tasa_num, tasa_den, inicio, fin)?;
        for a in abs {
            if !abstenciones.contains(&a) {
                abstenciones.push(a);
            }
        }
        muestras.push(capas);
    }
    let Some(primera) = muestras.first() else {
        return Ok((Vec::new(), abstenciones));
    };
    if muestras.iter().any(|m| m.len() != primera.len()) {
        abstenciones.push(
            "PRIMITIVAS_CAMBIAN_DE_CONTEO: el documento web gana/pierde primitivas en el rango; se hornean las del primer fotograma y el resto abstiene nombrado"
                .into(),
        );
    }
    let mut salida = primera.clone();
    for (indice, capa) in salida.iter_mut().enumerate() {
        let hornear = |extrae: &dyn Fn(&motion::Layer) -> f32| -> motion::Scalar {
            let mut valores: Vec<f32> = Vec::with_capacity(muestras.len());
            let mut ultimo = extrae(&primera[indice]);
            for m in &muestras {
                if let Some(c) = m.get(indice) {
                    ultimo = extrae(c);
                }
                valores.push(ultimo);
            }
            if valores.iter().all(|v| *v == valores[0]) {
                motion::Scalar::Constant(valores[0])
            } else {
                motion::Scalar::Animated(
                    valores
                        .into_iter()
                        .enumerate()
                        .map(|(frame, value)| motion::Key {
                            frame: frame as u64,
                            value,
                            bezier: [0.0, 0.0, 1.0, 1.0],
                        })
                        .collect(),
                )
            }
        };
        capa.x = hornear(&|c| c.x.at(0.0));
        capa.y = hornear(&|c| c.y.at(0.0));
        capa.width = hornear(&|c| c.width.at(0.0));
        capa.height = hornear(&|c| c.height.at(0.0));
        capa.rotation = hornear(&|c| c.rotation.at(0.0));
        capa.opacity = hornear(&|c| c.opacity.at(0.0));
    }
    if let Err(e) = (motion::Scene {
        layers: salida.clone(),
        ..Default::default()
    })
    .validate()
    {
        return Err(format!("{e}: {:?}", salida.first()));
    }
    Ok((salida, abstenciones))
}

fn capa_poligono(
    id: &str,
    puntos: &[[f32; 2]],
    relleno: Option<crate::web_ir::ColorIr>,
    opacidad: f32,
    cuadro: &crate::web_ir::FotogramaIr,
    inicio: u64,
    fin: u64,
) -> Option<motion::Layer> {
    let color = relleno?;
    if puntos.len() < 3 {
        return None;
    }
    // Decimación declarada por zancada si supera el presupuesto de
    // la forma motion (128 puntos): se conserva el contorno grueso.
    let paso = puntos.len().div_ceil(128).max(1);
    let puntos: Vec<[f32; 2]> = puntos.iter().step_by(paso).copied().collect();
    let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in &puntos {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let (w, h) = (max[0] - min[0], max[1] - min[1]);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let centro = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    Some(motion::Layer {
        id: id.to_string(),
        start: inicio,
        end: fin,
        shape: motion::Shape::Polygon {
            points: puntos
                .iter()
                .map(|p| {
                    [
                        ((p[0] - centro[0]) / w).clamp(-0.5, 0.5),
                        ((p[1] - centro[1]) / h).clamp(-0.5, 0.5),
                    ]
                })
                .collect(),
        },
        paint: motion::Paint::Solid {
            rgb: [color.r, color.g, color.b],
        },
        x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
        y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
        width: motion::Scalar::Constant(w / cuadro.alto),
        height: motion::Scalar::Constant(h / cuadro.alto),
        rotation: motion::Scalar::Constant(0.),
        opacity: motion::Scalar::Constant((opacidad * color.a).clamp(0.0, 1.0)),
        blend: motion::Blend::Normal,
    })
}

fn capa_trazo(
    id: &str,
    puntos: &[[f32; 2]],
    trazo: Option<crate::web_ir::ColorIr>,
    grosor: f32,
    opacidad: f32,
    cuadro: &crate::web_ir::FotogramaIr,
    inicio: u64,
    fin: u64,
) -> Option<motion::Layer> {
    let color = trazo?;
    if puntos.len() < 3 {
        return None;
    }
    let (mut min, mut max) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in puntos {
        for k in 0..2 {
            min[k] = min[k].min(p[k]);
            max[k] = max[k].max(p[k]);
        }
    }
    let (w, h) = ((max[0] - min[0]).max(1.0), (max[1] - min[1]).max(1.0));
    let centro = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    Some(motion::Layer {
        id: id.to_string(),
        start: inicio,
        end: fin,
        shape: motion::Shape::WindingStroke {
            contours: vec![
                puntos
                    .iter()
                    .map(|p| {
                    [
                        ((p[0] - centro[0]) / w).clamp(-0.5, 0.5),
                        ((p[1] - centro[1]) / h).clamp(-0.5, 0.5),
                    ]
                })
                    .collect(),
            ],
            width: (grosor / cuadro.alto).clamp(0.0001, 0.04),
        },
        paint: motion::Paint::Solid {
            rgb: [color.r, color.g, color.b],
        },
        x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
        y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
        width: motion::Scalar::Constant(w / cuadro.alto),
        height: motion::Scalar::Constant(h / cuadro.alto),
        rotation: motion::Scalar::Constant(0.),
        opacity: motion::Scalar::Constant((opacidad * color.a).clamp(0.0, 1.0)),
        blend: motion::Blend::Normal,
    })
}

/// Aplana una ruta SVG (líneas y Bézier) a polígono determinista:
/// cúbica en 16 pasos, cuadrática en 12, declarados.
fn aplanar_ruta(segmentos: &[crate::web_ir::SegmentoRuta]) -> Vec<[f32; 2]> {
    use crate::web_ir::SegmentoRuta;
    let mut puntos = Vec::new();
    let mut actual = [0.0f32; 2];
    let mut inicio = [0.0f32; 2];
    for segmento in segmentos {
        match *segmento {
            SegmentoRuta::Mover(p) => {
                actual = p;
                inicio = p;
                puntos.push(p);
            }
            SegmentoRuta::Linea(p) => {
                actual = p;
                puntos.push(p);
            }
            SegmentoRuta::Cubica {
                control1,
                control2,
                fin,
            } => {
                for i in 1..=16 {
                    let t = i as f32 / 16.0;
                    let u = 1.0 - t;
                    puntos.push(std::array::from_fn(|k| {
                        u * u * u * actual[k]
                            + 3.0 * u * u * t * control1[k]
                            + 3.0 * u * t * t * control2[k]
                            + t * t * t * fin[k]
                    }));
                }
                actual = fin;
            }
            SegmentoRuta::Cuadratica { control, fin } => {
                for i in 1..=12 {
                    let t = i as f32 / 12.0;
                    let u = 1.0 - t;
                    puntos.push(std::array::from_fn(|k| {
                        u * u * actual[k] + 2.0 * u * t * control[k] + t * t * fin[k]
                    }));
                }
                actual = fin;
            }
            SegmentoRuta::Cerrar => {
                actual = inicio;
            }
        }
    }
    puntos
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_a_capas_y_script_rechazado() {
        let svg = "<svg width=\"100\" height=\"100\"><rect x=\"10\" y=\"10\" width=\"50\" height=\"50\" fill=\"#ff0000\"/></svg>";
        let (capas, _) = web_a_capas(svg, 0, 30, 1, 0, 60).unwrap();
        assert_eq!(capas.len(), 1);
        assert!(web_a_capas("<svg><script>alert(1)</script></svg>", 0, 30, 1, 0, 10).is_err());
        // Rect animado SMIL: cada fotograma convierte y valida.
        let anim = "<svg width=\"128\" height=\"72\"><rect id=\"caja\" x=\"0\" y=\"0\" width=\"32\" height=\"36\" fill=\"#00ff00\" opacity=\"0.8\"><animate attributeName=\"x\" from=\"0\" to=\"64\" begin=\"0s\" dur=\"2s\" fill=\"freeze\"/></rect></svg>";
        let (c0, _) = web_a_capas(anim, 0, 30, 1, 0, 60).unwrap();
        let (c30, _) = web_a_capas(anim, 30, 30, 1, 0, 60).unwrap();
        assert!((c30[0].x.at(0.0) - c0[0].x.at(0.0)).abs() > 0.05, "{:?} vs {:?}", c0[0].x, c30[0].x);
    }

    #[test]
    fn rango_hornea_animacion_no_congelada() {
        // I-06: el horneado por rango evalúa cada fotograma; una
        // animación SMIL de x produce claves que se mueven (antes
        // el nodo IR congelaba en el fotograma 0).
        let svg = "<svg width=\"200\" height=\"100\"><rect x=\"10\" y=\"10\" width=\"20\" height=\"20\" fill=\"#ff0000\"><animate attributeName=\"x\" from=\"10\" to=\"110\" begin=\"0s\" dur=\"1s\" fill=\"freeze\"/></rect></svg>";
let (capas, _) = web_a_capas_rango(svg, 0, 30, 30, 1, 0).unwrap();
        assert_eq!(capas.len(), 1);
        let x0 = capas[0].x.at(0.0);
        let x29 = capas[0].x.at(29.0);
        assert!(x29 > x0 + 0.1, "x se mueve: {x0} -> {x29}");
        assert!(matches!(capas[0].x, motion::Scalar::Animated(_)));
    }
}
