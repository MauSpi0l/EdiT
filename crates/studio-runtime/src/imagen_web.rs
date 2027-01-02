//! Imagen ↔ código ↔ web ↔ video ↔ 3D sincronizados (fase 4).
//!
//! Une las dos piezas existentes que no se hablaban: el documento
//! editable de `douno-edit-analysis::imagen_codigo` (segmentación,
//! paleta, layout/tipografía, OCR opcional, híbrido raster, SVG/HTML
//! con mapeo estable) y el motor web declarativo
//! `douno-estabilidad::web_ir` (variables, componentes, layout
//! flex/grid, expresiones, JS aislado con reloj racional,
//! serializador canónico). Este módulo es el llamador real:
//!
//! - Clase del journal `imagen_web`: pieza con código del documento,
//!   SVG editable y residuo raster opcional, validada en cada
//!   transacción (ids estables casan entre código y SVG) y compuesta
//!   en preview/entrega por `panel::capas_de_registros` horneando
//!   cuadro a cuadro la evaluación racional (animaciones,
//!   expresiones y JS aislado) a claves motion.
//! - Sincronización trilateral código↔SVG con base común: cada campo
//!   de cada capa se fusiona a tres bandas; lo que cambia en ambos
//!   lados distinto es conflicto tipado con política de resolución
//!   declarada, nunca sobrescritura silenciosa.
//! - Video: render por fotograma racional del SVG (JS/expresiones
//!   incluidos) + residuo híbrido compuesto; 3D: la silueta de una
//!   capa extruida a objeto PBR por la puerta de `grafo_web3d`.
//!
//! Frontera declarada: el residuo raster no tiene pintura bitmap en
//! motion, así que en capas de preview viaja el vector y el residuo
//! se compone en `render_video` (motivos de la pieza lo dicen); el
//! texto web sin glifo en la ruta motion se abstiene nombrado.

use super::{Result, err};
use douno_edit_analysis::huella::RgbFrame;
use douno_edit_analysis::imagen_codigo::{
    AnalisisLayout, CapaImagen, ConfigImagen, DocumentoImagen, FidelidadCompleta, ReconocedorTexto,
    ResiduoRaster, TextoReconocido, analizar_layout, hibrido_desde_imagen,
};
use douno_estabilidad::web_ir::{self, FotogramaIr, PrimitivaIr, SegmentoRuta};
use douno_linear_render::scene3d::Objeto;
use douno_motion_graphics as motion;
use douno_nucleos::foto3d::MallaExtruida;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Pieza journalada imagen-código-web.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PiezaImagenWeb {
    pub start: u64,
    pub end: u64,
    pub fps_num: u32,
    pub fps_den: u32,
    /// Código canónico del documento imagen (`a_codigo`).
    pub codigo: String,
    /// SVG editable con los mismos ids de capa (`a_svg` o editado).
    pub svg: String,
    /// Código del residuo raster híbrido, si la pieza lo lleva.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residuo_codigo: Option<String>,
}

fn fallo<T>(mensaje: impl Into<String>) -> Result<T> {
    Err(err(mensaje))
}

/// Documento imagen de la pieza (desde el código).
pub fn documento_de(p: &PiezaImagenWeb) -> Result<DocumentoImagen> {
    DocumentoImagen::desde_codigo(&p.codigo).map_err(err)
}

/// Validación de la pieza: código y SVG describen las mismas capas
/// con ids estables, el SVG parsea en el motor web y el residuo casa
/// con el lienzo. Corre en cada transacción del journal.
pub fn validar_pieza(p: &PiezaImagenWeb) -> Result<()> {
    if p.start >= p.end || p.end - p.start > 4096 {
        return fallo("imagen_web: rango de frames fuera de 1..=4096");
    }
    if p.fps_num == 0 || p.fps_den == 0 {
        return fallo("imagen_web: tasa fps racional inválida");
    }
    let doc = documento_de(p)?;
    let desde_svg = DocumentoImagen::desde_svg(&p.svg).map_err(err)?;
    if desde_svg.ancho != doc.ancho || desde_svg.alto != doc.alto {
        return fallo(format!(
            "imagen_web: lienzo SVG {}x{} no casa con el código {}x{}",
            desde_svg.ancho, desde_svg.alto, doc.ancho, doc.alto
        ));
    }
    let ids_codigo: Vec<&str> = doc.capas.iter().map(|c| c.nombre.as_str()).collect();
    let ids_svg: Vec<&str> = desde_svg.capas.iter().map(|c| c.nombre.as_str()).collect();
    if ids_codigo != ids_svg {
        return fallo(format!(
            "imagen_web: ids de capa no casan código {ids_codigo:?} vs SVG {ids_svg:?}; sincroniza antes de aprobar"
        ));
    }
    web_ir::parsear_documento(&p.svg)
        .map_err(|a| err(format!("imagen_web: SVG {}: {}", a.codigo, a.motivo)))?;
    if let Some(residuo) = &p.residuo_codigo {
        let residuo = ResiduoRaster::desde_codigo(residuo).map_err(err)?;
        for tesela in &residuo.teselas {
            if tesela.x + tesela.ancho > doc.ancho || tesela.y + tesela.alto > doc.alto {
                return fallo("imagen_web: tesela de residuo fuera del lienzo");
            }
        }
    }
    Ok(())
}

pub fn validar_payload(payload: &serde_json::Value) -> Result<()> {
    let p: PiezaImagenWeb = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

/// Motivos visibles de la pieza para el journal.
pub fn motivos_de(p: &PiezaImagenWeb) -> Vec<String> {
    let Ok(doc) = documento_de(p) else {
        return Vec::new();
    };
    let mut motivos = vec![format!(
        "imagen-código-web {}x{}: {} capas editables sincronizadas código↔SVG, frames {}..{} a {}/{} fps, digest {}",
        doc.ancho,
        doc.alto,
        doc.capas.len(),
        p.start,
        p.end,
        p.fps_num,
        p.fps_den,
        &doc.digest()[..12]
    )];
    if let Some(residuo) = &p.residuo_codigo {
        if let Ok(residuo) = ResiduoRaster::desde_codigo(residuo) {
            motivos.push(format!(
                "híbrido raster: {} teselas ({} bytes) se componen en render de video; en capas de preview viaja el vector",
                residuo.teselas.len(),
                residuo.bytes()
            ));
        }
    }
    motivos
}

/// Operación del journal para la pieza (panel-op imagen_web).
pub fn op_pieza(id: &str, p: &PiezaImagenWeb) -> Result<super::commands::Edit> {
    super::panel::op_registro(id, "imagen_web", serde_json::to_value(p)?)
}

/// SVG de partida del formulario del catálogo: dos capas con ids
/// estables que `desde_svg` lee tal cual; la persona lo edita
/// (colores, formas, capas) y al aplicar entra sincronizado.
pub const PLANTILLA_SVG: &str = "<svg width=\"320\" height=\"180\">\n  <path id=\"fondo\" d=\"M 0 0 L 320 0 L 320 180 L 0 180 Z\" fill=\"#182048\"/>\n  <path id=\"acento\" d=\"M 40 60 L 280 60 L 280 120 L 40 120 Z\" fill=\"#a6a0f4\"/>\n</svg>\n";

/// Pieza desde un SVG editable (formulario del catálogo / ECAP):
/// el documento se lee del SVG y código+SVG canónicos se derivan
/// del mismo documento, así nacen sincronizados por construcción.
/// SVG ilegible o sin capas se abstiene nombrándolo, nunca entra
/// una pieza vacía.
pub fn pieza_desde_svg(
    svg: &str,
    start: u64,
    end: u64,
    fps_num: u32,
    fps_den: u32,
) -> Result<PiezaImagenWeb> {
    let doc = DocumentoImagen::desde_svg(svg)
        .map_err(|e| err(format!("imagen_web: SVG no legible como capas: {e}")))?;
    if doc.capas.is_empty() {
        return fallo(
            "imagen_web: el SVG no trae capas <path id=...> que editar; pega un SVG con capas o parte de la plantilla",
        );
    }
    let pieza = PiezaImagenWeb {
        start,
        end,
        fps_num,
        fps_den,
        codigo: doc.a_codigo(),
        svg: doc.a_svg(),
        residuo_codigo: None,
    };
    validar_pieza(&pieza)?;
    Ok(pieza)
}

// ------------------------------------------------------------- creación

/// Informe de crear la pieza desde una imagen real.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InformeImagenWeb {
    pub fidelidad_vector: FidelidadCompleta,
    pub fidelidad_hibrido: FidelidadCompleta,
    pub layout: AnalisisLayout,
    /// Texto OCR por línea detectada (vacío si no hay líneas o el
    /// reconocedor se abstuvo; la abstención va en `abstenciones`).
    pub textos: Vec<TextoReconocido>,
    pub abstenciones: Vec<String>,
    pub teselas_residuo: usize,
    pub bytes_residuo: usize,
}

/// Imagen → pieza sincronizada: vectoriza, mide fidelidad completa,
/// captura residuo híbrido, analiza layout/tipografía y reconoce
/// texto con el OCR enchufado (opcional).
#[allow(clippy::too_many_arguments)]
pub fn pieza_desde_imagen(
    rgb: &[u8],
    ancho: usize,
    alto: usize,
    config: ConfigImagen,
    tesela_px: usize,
    umbral_delta_e: f64,
    start: u64,
    end: u64,
    fps_num: u32,
    fps_den: u32,
    ocr: &dyn ReconocedorTexto,
) -> Result<(PiezaImagenWeb, InformeImagenWeb)> {
    let (hibrido, antes, despues) = hibrido_desde_imagen(
        RgbFrame {
            width: ancho,
            height: alto,
            rgb,
        },
        config,
        tesela_px,
        umbral_delta_e,
    )
    .map_err(err)?;
    let layout = analizar_layout(&hibrido.documento);
    let fondo = hibrido
        .documento
        .paleta
        .first()
        .map(|c| c.rgb)
        .unwrap_or([0, 0, 0]);
    let mut textos = Vec::new();
    let mut abstenciones = Vec::new();
    for linea in &layout.lineas_texto {
        match ocr.reconocer(linea, rgb, ancho, alto, fondo) {
            Ok(texto) => textos.push(texto),
            Err(motivo) => abstenciones.push(motivo),
        }
    }
    let pieza = PiezaImagenWeb {
        start,
        end,
        fps_num,
        fps_den,
        codigo: hibrido.documento.a_codigo(),
        svg: hibrido.documento.a_svg(),
        residuo_codigo: if hibrido.residuo.teselas.is_empty() {
            None
        } else {
            Some(hibrido.residuo.a_codigo())
        },
    };
    validar_pieza(&pieza)?;
    let informe = InformeImagenWeb {
        fidelidad_vector: antes,
        fidelidad_hibrido: despues,
        layout,
        textos,
        abstenciones,
        teselas_residuo: hibrido.residuo.teselas.len(),
        bytes_residuo: hibrido.residuo.bytes(),
    };
    Ok((pieza, informe))
}

/// Plantilla web reutilizable: parsea el SVG plantilla, fija
/// variables y devuelve el SVG instanciado canónico. Los componentes
/// `<template>/<use>` del propio SVG se expanden al parsear.
pub fn instanciar_plantilla_svg(plantilla: &str, variables: &[(String, String)]) -> Result<String> {
    let mut doc = web_ir::parsear_documento(plantilla)
        .map_err(|a| err(format!("plantilla web {}: {}", a.codigo, a.motivo)))?;
    for (nombre, valor) in variables {
        let nombre = nombre.strip_prefix("--").unwrap_or(nombre).to_string();
        match doc.variables.iter_mut().find(|(n, _)| n == &nombre) {
            Some(e) => e.1 = valor.clone(),
            None => doc.variables.push((nombre, valor.clone())),
        }
    }
    Ok(doc.a_svg())
}

// -------------------------------------------------------- sincronización

/// Política cuando código y SVG cambian el mismo campo distinto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoliticaConflicto {
    CodigoManda,
    SvgManda,
    /// Conserva el valor base y deja el conflicto para el humano.
    Manual,
}

/// Conflicto tipado de sincronización, con los tres valores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConflictoSync {
    pub capa: String,
    pub campo: String,
    pub base: String,
    pub codigo: String,
    pub svg: String,
    pub resolucion: String,
}

/// Resultado de sincronizar: ambas representaciones regeneradas
/// desde el documento fusionado (mismos ids, mismo digest).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ResultadoSync {
    pub codigo: String,
    pub svg: String,
    pub digest: String,
    pub conflictos: Vec<ConflictoSync>,
    /// Cambios propagados sin conflicto, descritos por capa/campo.
    pub propagados: Vec<String>,
}

fn campos_capa(capa: &CapaImagen) -> Vec<(&'static str, String)> {
    let t = &capa.transformacion;
    vec![
        (
            "color",
            format!(
                "#{:02X}{:02X}{:02X}",
                capa.color_rgb[0], capa.color_rgb[1], capa.color_rgb[2]
            ),
        ),
        ("dx", format!("{:.6}", t.dx)),
        ("dy", format!("{:.6}", t.dy)),
        ("escala", format!("{:.6}", t.escala)),
        ("rotacion", format!("{:.6}", t.rotacion_grados)),
        ("opacidad", format!("{:.6}", t.opacidad)),
        (
            "contorno",
            capa.contorno
                .iter()
                .map(|p| format!("{:.6},{:.6}", p[0], p[1]))
                .collect::<Vec<_>>()
                .join(";"),
        ),
    ]
}

fn aplicar_campo(capa: &mut CapaImagen, campo: &str, valor: &str) {
    match campo {
        "color" => {
            if valor.len() == 7 {
                let canal = |i: usize| u8::from_str_radix(&valor[i..i + 2], 16).unwrap_or(0);
                capa.color_rgb = [canal(1), canal(3), canal(5)];
            }
        }
        "dx" => capa.transformacion.dx = valor.parse().unwrap_or(capa.transformacion.dx),
        "dy" => capa.transformacion.dy = valor.parse().unwrap_or(capa.transformacion.dy),
        "escala" => {
            capa.transformacion.escala = valor.parse().unwrap_or(capa.transformacion.escala)
        }
        "rotacion" => {
            capa.transformacion.rotacion_grados =
                valor.parse().unwrap_or(capa.transformacion.rotacion_grados)
        }
        "opacidad" => {
            capa.transformacion.opacidad = valor.parse().unwrap_or(capa.transformacion.opacidad)
        }
        "contorno" => {
            let puntos: Vec<[f64; 2]> = valor
                .split(';')
                .filter_map(|p| {
                    let (x, y) = p.split_once(',')?;
                    Some([x.parse().ok()?, y.parse().ok()?])
                })
                .collect();
            if puntos.len() >= 3 {
                capa.contorno = puntos;
            }
        }
        _ => {}
    }
}

/// Sincronización trilateral código↔SVG sobre la base común.
///
/// - Campo cambiado en un solo lado: se propaga al otro.
/// - Campo cambiado en ambos igual: queda.
/// - Campo cambiado en ambos distinto: conflicto tipado, resuelto
///   por la política declarada (manual conserva base).
/// - Capa añadida en un lado: entra; borrada en un lado sin cambios
///   en el otro: sale; borrada contra modificada: conflicto.
/// - Orden de pintado: manda el lado que lo cambió; si ambos, el
///   del código con conflicto registrado.
pub fn sincronizar(
    base_codigo: &str,
    codigo_nuevo: &str,
    svg_nuevo: &str,
    politica: PoliticaConflicto,
) -> Result<ResultadoSync> {
    let base = DocumentoImagen::desde_codigo(base_codigo).map_err(err)?;
    let codigo = DocumentoImagen::desde_codigo(codigo_nuevo).map_err(err)?;
    let svg = DocumentoImagen::desde_svg(svg_nuevo).map_err(err)?;
    if codigo.ancho != base.ancho
        || codigo.alto != base.alto
        || svg.ancho != base.ancho
        || svg.alto != base.alto
    {
        return fallo("sync imagen-web: el lienzo no puede cambiar en la sincronización");
    }
    let por_nombre = |doc: &DocumentoImagen| -> BTreeMap<String, CapaImagen> {
        doc.capas
            .iter()
            .map(|c| (c.nombre.clone(), c.clone()))
            .collect()
    };
    let (mapa_base, mapa_codigo, mapa_svg) =
        (por_nombre(&base), por_nombre(&codigo), por_nombre(&svg));
    let mut conflictos = Vec::new();
    let mut propagados = Vec::new();
    let mut fusionadas: BTreeMap<String, CapaImagen> = BTreeMap::new();

    let nombres: std::collections::BTreeSet<&String> = mapa_base
        .keys()
        .chain(mapa_codigo.keys())
        .chain(mapa_svg.keys())
        .collect();
    for nombre in nombres {
        let (b, c, s) = (
            mapa_base.get(nombre),
            mapa_codigo.get(nombre),
            mapa_svg.get(nombre),
        );
        match (b, c, s) {
            (None, Some(c), None) => {
                propagados.push(format!("{nombre}: capa añadida en código"));
                fusionadas.insert(nombre.clone(), c.clone());
            }
            (None, None, Some(s)) => {
                propagados.push(format!("{nombre}: capa añadida en SVG"));
                fusionadas.insert(nombre.clone(), s.clone());
            }
            (None, Some(c), Some(s)) => {
                if c == s {
                    fusionadas.insert(nombre.clone(), c.clone());
                } else {
                    conflictos.push(ConflictoSync {
                        capa: nombre.clone(),
                        campo: "existencia".into(),
                        base: "ausente".into(),
                        codigo: "añadida".into(),
                        svg: "añadida distinta".into(),
                        resolucion: match politica {
                            PoliticaConflicto::SvgManda => "svg".into(),
                            _ => "codigo".into(),
                        },
                    });
                    fusionadas.insert(
                        nombre.clone(),
                        if politica == PoliticaConflicto::SvgManda {
                            s.clone()
                        } else {
                            c.clone()
                        },
                    );
                }
            }
            (Some(b), None, Some(s)) => {
                if s == b {
                    propagados.push(format!("{nombre}: capa borrada en código"));
                } else {
                    conflictos.push(ConflictoSync {
                        capa: nombre.clone(),
                        campo: "existencia".into(),
                        base: "presente".into(),
                        codigo: "borrada".into(),
                        svg: "modificada".into(),
                        resolucion: match politica {
                            PoliticaConflicto::CodigoManda => "codigo (borrada)".into(),
                            PoliticaConflicto::SvgManda => "svg (conservada)".into(),
                            PoliticaConflicto::Manual => "manual (conservada base)".into(),
                        },
                    });
                    match politica {
                        PoliticaConflicto::CodigoManda => {}
                        PoliticaConflicto::SvgManda => {
                            fusionadas.insert(nombre.clone(), s.clone());
                        }
                        PoliticaConflicto::Manual => {
                            fusionadas.insert(nombre.clone(), b.clone());
                        }
                    }
                }
            }
            (Some(b), Some(c), None) => {
                if c == b {
                    propagados.push(format!("{nombre}: capa borrada en SVG"));
                } else {
                    conflictos.push(ConflictoSync {
                        capa: nombre.clone(),
                        campo: "existencia".into(),
                        base: "presente".into(),
                        codigo: "modificada".into(),
                        svg: "borrada".into(),
                        resolucion: match politica {
                            PoliticaConflicto::SvgManda => "svg (borrada)".into(),
                            PoliticaConflicto::CodigoManda => "codigo (conservada)".into(),
                            PoliticaConflicto::Manual => "manual (conservada base)".into(),
                        },
                    });
                    match politica {
                        PoliticaConflicto::SvgManda => {}
                        PoliticaConflicto::CodigoManda => {
                            fusionadas.insert(nombre.clone(), c.clone());
                        }
                        PoliticaConflicto::Manual => {
                            fusionadas.insert(nombre.clone(), b.clone());
                        }
                    }
                }
            }
            (Some(_), None, None) => {
                propagados.push(format!("{nombre}: capa borrada en ambos"));
            }
            (Some(b), Some(c), Some(s)) => {
                let mut fusionada = b.clone();
                let campos_b = campos_capa(b);
                let campos_c = campos_capa(c);
                let campos_s = campos_capa(s);
                for (i, (campo, valor_b)) in campos_b.iter().enumerate() {
                    let valor_c = &campos_c[i].1;
                    let valor_s = &campos_s[i].1;
                    if valor_c == valor_s {
                        aplicar_campo(&mut fusionada, campo, valor_c);
                    } else if valor_c == valor_b {
                        aplicar_campo(&mut fusionada, campo, valor_s);
                        propagados.push(format!("{nombre}.{campo}: SVG → código ({valor_s})"));
                    } else if valor_s == valor_b {
                        aplicar_campo(&mut fusionada, campo, valor_c);
                        propagados.push(format!("{nombre}.{campo}: código → SVG ({valor_c})"));
                    } else {
                        let (valor, resolucion) = match politica {
                            PoliticaConflicto::CodigoManda => (valor_c, "codigo"),
                            PoliticaConflicto::SvgManda => (valor_s, "svg"),
                            PoliticaConflicto::Manual => (valor_b, "manual (base)"),
                        };
                        conflictos.push(ConflictoSync {
                            capa: nombre.clone(),
                            campo: campo.to_string(),
                            base: valor_b.clone(),
                            codigo: valor_c.clone(),
                            svg: valor_s.clone(),
                            resolucion: resolucion.into(),
                        });
                        aplicar_campo(&mut fusionada, campo, valor);
                    }
                }
                fusionadas.insert(nombre.clone(), fusionada);
            }
            (None, None, None) => unreachable!(),
        }
    }

    // Orden de pintado a tres bandas.
    let orden = |doc: &DocumentoImagen| -> Vec<String> {
        doc.capas
            .iter()
            .map(|c| c.nombre.clone())
            .filter(|n| fusionadas.contains_key(n))
            .collect()
    };
    let (orden_base, orden_codigo, orden_svg) = (orden(&base), orden(&codigo), orden(&svg));
    let mut orden_final = if orden_codigo == orden_svg {
        orden_codigo.clone()
    } else if orden_codigo == orden_base {
        propagados.push("orden: SVG → código".into());
        orden_svg.clone()
    } else if orden_svg == orden_base {
        propagados.push("orden: código → SVG".into());
        orden_codigo.clone()
    } else {
        conflictos.push(ConflictoSync {
            capa: "*".into(),
            campo: "orden".into(),
            base: orden_base.join(","),
            codigo: orden_codigo.join(","),
            svg: orden_svg.join(","),
            resolucion: match politica {
                PoliticaConflicto::SvgManda => "svg".into(),
                PoliticaConflicto::Manual => "manual (base)".into(),
                PoliticaConflicto::CodigoManda => "codigo".into(),
            },
        });
        match politica {
            PoliticaConflicto::SvgManda => orden_svg.clone(),
            PoliticaConflicto::Manual => orden_base.clone(),
            PoliticaConflicto::CodigoManda => orden_codigo.clone(),
        }
    };
    for nombre in fusionadas.keys() {
        if !orden_final.contains(nombre) {
            orden_final.push(nombre.clone());
        }
    }
    let capas: Vec<CapaImagen> = orden_final
        .iter()
        .filter_map(|n| fusionadas.remove(n))
        .collect();
    // Paleta: manda el lado que la cambió.
    let paleta = if codigo.paleta != base.paleta {
        codigo.paleta.clone()
    } else {
        svg.paleta.clone()
    };
    let documento = DocumentoImagen {
        version: base.version,
        ancho: base.ancho,
        alto: base.alto,
        paleta,
        capas,
    };
    documento.validar().map_err(err)?;
    Ok(ResultadoSync {
        codigo: documento.a_codigo(),
        svg: documento.a_svg(),
        digest: documento.digest(),
        conflictos,
        propagados,
    })
}

// ------------------------------------------------------- video y capas

fn aplanar_ruta(segmentos: &[SegmentoRuta]) -> Vec<[f32; 2]> {
    let mut puntos = Vec::new();
    let mut actual = [0.0f32; 2];
    for seg in segmentos {
        match seg {
            SegmentoRuta::Mover(p) | SegmentoRuta::Linea(p) => {
                actual = *p;
                puntos.push(*p);
            }
            SegmentoRuta::Cubica {
                control1,
                control2,
                fin,
            } => {
                for paso in 1..=12 {
                    let t = paso as f32 / 12.0;
                    let u = 1.0 - t;
                    puntos.push([
                        u * u * u * actual[0]
                            + 3.0 * u * u * t * control1[0]
                            + 3.0 * u * t * t * control2[0]
                            + t * t * t * fin[0],
                        u * u * u * actual[1]
                            + 3.0 * u * u * t * control1[1]
                            + 3.0 * u * t * t * control2[1]
                            + t * t * t * fin[1],
                    ]);
                }
                actual = *fin;
            }
            SegmentoRuta::Cuadratica { control, fin } => {
                for paso in 1..=8 {
                    let t = paso as f32 / 8.0;
                    let u = 1.0 - t;
                    puntos.push([
                        u * u * actual[0] + 2.0 * u * t * control[0] + t * t * fin[0],
                        u * u * actual[1] + 2.0 * u * t * control[1] + t * t * fin[1],
                    ]);
                }
                actual = *fin;
            }
            SegmentoRuta::Cerrar => {}
        }
    }
    puntos
}

fn capa_de_puntos(
    id: &str,
    puntos: &[[f32; 2]],
    color: web_ir::ColorIr,
    opacidad: f32,
    cuadro: &FotogramaIr,
    inicio: u64,
    fin: u64,
) -> Option<motion::Layer> {
    if puntos.len() < 3 {
        return None;
    }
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
                .map(|p| [(p[0] - centro[0]) / w, (p[1] - centro[1]) / h])
                .collect(),
        },
        paint: motion::Paint::Solid {
            rgb: [color.r, color.g, color.b],
        },
        x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
        y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
        width: motion::Scalar::Constant(w / cuadro.alto),
        height: motion::Scalar::Constant(h / cuadro.alto),
        rotation: motion::Scalar::Constant(0.0),
        opacity: motion::Scalar::Constant((opacidad * color.a).clamp(0.0, 1.0)),
        blend: motion::Blend::Normal,
    })
}

/// Primitivas web evaluadas → capas motion (mismo camino preview/
/// entrega). Texto sin glifo en esta ruta: abstención nombrada.
pub fn capas_de_cuadro(
    cuadro: &FotogramaIr,
    prefijo: &str,
    inicio: u64,
    fin: u64,
) -> Result<(Vec<motion::Layer>, Vec<String>)> {
    let mut capas = Vec::new();
    let mut abstenciones = Vec::new();
    for primitiva in &cuadro.primitivas {
        let capa = match primitiva {
            PrimitivaIr::Poligono {
                id,
                puntos,
                relleno,
                opacidad,
                ..
            } => relleno.and_then(|c| {
                capa_de_puntos(
                    &format!("{prefijo}:{id}"),
                    puntos,
                    c,
                    *opacidad,
                    cuadro,
                    inicio,
                    fin,
                )
            }),
            PrimitivaIr::Ruta {
                id,
                segmentos,
                relleno,
                trazo,
                opacidad,
                ..
            } => {
                let puntos = aplanar_ruta(segmentos);
                relleno.or(*trazo).and_then(|c| {
                    capa_de_puntos(
                        &format!("{prefijo}:{id}"),
                        &puntos,
                        c,
                        *opacidad,
                        cuadro,
                        inicio,
                        fin,
                    )
                })
            }
            PrimitivaIr::Elipse {
                id,
                centro,
                rx,
                ry,
                relleno,
                opacidad,
                ..
            } => relleno.map(|c| motion::Layer {
                id: format!("{prefijo}:{id}"),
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
                rotation: motion::Scalar::Constant(0.0),
                opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                blend: motion::Blend::Normal,
            }),
            PrimitivaIr::Linea {
                id,
                desde,
                hasta,
                trazo,
                grosor_trazo,
                opacidad,
            } => trazo.and_then(|c| {
                let centro = [(desde[0] + hasta[0]) / 2.0, (desde[1] + hasta[1]) / 2.0];
                let largo = ((hasta[0] - desde[0]).powi(2) + (hasta[1] - desde[1]).powi(2)).sqrt();
                if largo <= 0.0 {
                    return None;
                }
                Some(motion::Layer {
                    id: format!("{prefijo}:{id}"),
                    start: inicio,
                    end: fin,
                    shape: motion::Shape::Line {
                        width: (grosor_trazo / cuadro.alto).clamp(0.001, 1.0),
                    },
                    paint: motion::Paint::Solid {
                        rgb: [c.r, c.g, c.b],
                    },
                    x: motion::Scalar::Constant((centro[0] - cuadro.ancho / 2.0) / cuadro.alto),
                    y: motion::Scalar::Constant((centro[1] - cuadro.alto / 2.0) / cuadro.alto),
                    width: motion::Scalar::Constant(largo / cuadro.alto),
                    height: motion::Scalar::Constant((grosor_trazo / cuadro.alto).max(0.001)),
                    rotation: motion::Scalar::Constant(
                        (hasta[1] - desde[1])
                            .atan2(hasta[0] - desde[0])
                            .to_degrees(),
                    ),
                    opacity: motion::Scalar::Constant((opacidad * c.a).clamp(0.0, 1.0)),
                    blend: motion::Blend::Normal,
                })
            }),
            PrimitivaIr::Texto { id, contenido, .. } => {
                abstenciones.push(format!(
                    "TEXTO_SIN_GLIFO_MOTION: {id} {contenido:?} se compone por la ruta tipográfica, no por capas imagen-web"
                ));
                None
            }
        };
        if let Some(capa) = capa {
            capas.push(capa);
        }
    }
    Ok((capas, abstenciones))
}

/// Capas de la pieza para preview/entrega: hornea la evaluación
/// racional (animaciones + expresiones + JS aislado) cuadro a cuadro
/// a claves motion x/y/ancho/alto/opacidad por capa estable.
pub fn capas_de_pieza(p: &PiezaImagenWeb, id: &str, frames: u64) -> Result<Vec<motion::Layer>> {
    validar_pieza(p)?;
    if p.end > frames {
        return fallo(format!(
            "imagen_web {id} fuera de la secuencia ({} > {frames} frames)",
            p.end
        ));
    }
    // Horneado web único (I-06): mismo `web_a_capas_rango` que
    // web.compile y el nodo IR; el reloj de la pieza es local
    // (fotograma 0 en su start), de ahí el offset negativo.
    let (mut capas, _abstenciones) = douno_estabilidad::web_capas::web_a_capas_rango(
        &p.svg,
        p.start,
        p.end,
        p.fps_num,
        p.fps_den,
        -(p.start as i64),
    )
    .map_err(err)?;
    for capa in &mut capas {
        capa.id = format!("panel:{id}:{}", capa.id);
    }
    Ok(capas)
}

/// Video de la pieza: fotogramas RGB8 por evaluación racional del
/// SVG con el residuo híbrido compuesto encima.
pub fn render_video(p: &PiezaImagenWeb, frames: u64) -> Result<Vec<Vec<u8>>> {
    validar_pieza(p)?;
    if frames == 0 || frames > 600 {
        return fallo("imagen_web: frames de video fuera de 1..=600");
    }
    let doc_imagen = documento_de(p)?;
    let doc = web_ir::parsear_documento(&p.svg)
        .map_err(|a| err(format!("imagen_web: SVG {}: {}", a.codigo, a.motivo)))?;
    let residuo = match &p.residuo_codigo {
        Some(codigo) => Some(ResiduoRaster::desde_codigo(codigo).map_err(err)?),
        None => None,
    };
    let fondo = doc_imagen
        .paleta
        .first()
        .map(|c| {
            c.rgb
                .map(|v| douno_motion_graphics::render_rgb::srgb_a_lineal(v as f32 / 255.0))
        })
        .unwrap_or([0.0; 3]);
    let mut salida = Vec::with_capacity(frames as usize);
    for frame in 0..frames {
        let cuadro = doc
            .evaluar_racional(frame, p.fps_num as u64, p.fps_den as u64)
            .map_err(|a| {
                err(format!(
                    "imagen_web frame {frame}: {} {}",
                    a.codigo, a.motivo
                ))
            })?;
        let (capas, _abstenciones) = capas_de_cuadro(&cuadro, "video", 0, frames)?;
        let escena = motion::Scene {
            layers: capas,
            shutter: 0.0,
            temporal_samples: 0,
            ..Default::default()
        };
        let mut render = escena
            .render_rgb(doc_imagen.ancho, doc_imagen.alto, frame, fondo)
            .map_err(err)?;
        if let Some(residuo) = &residuo {
            residuo.componer(&mut render, doc_imagen.ancho, doc_imagen.alto);
        }
        salida.push(render);
    }
    Ok(salida)
}

// ------------------------------------------------------------------ 3D

/// Triangulación ear-clipping de un polígono simple (la silueta de
/// una capa), determinista.
fn triangular(puntos: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let n = puntos.len();
    if n < 3 {
        return Vec::new();
    }
    let area2: f32 = (0..n)
        .map(|i| {
            let a = puntos[i];
            let b = puntos[(i + 1) % n];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let mut indices: Vec<usize> = (0..n).collect();
    if area2 < 0.0 {
        indices.reverse();
    }
    let cruz = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> f32 {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let dentro = |p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]| -> bool {
        cruz(a, b, p) >= 0.0 && cruz(b, c, p) >= 0.0 && cruz(c, a, p) >= 0.0
    };
    let mut triangulos = Vec::new();
    let mut guardia = 0usize;
    while indices.len() > 3 && guardia < n * n * 4 {
        guardia += 1;
        let m = indices.len();
        let mut cortado = false;
        for i in 0..m {
            let (ia, ib, ic) = (indices[(i + m - 1) % m], indices[i], indices[(i + 1) % m]);
            let (a, b, c) = (puntos[ia], puntos[ib], puntos[ic]);
            if cruz(a, b, c) <= 0.0 {
                continue;
            }
            let ocupado = indices
                .iter()
                .any(|&j| j != ia && j != ib && j != ic && dentro(puntos[j], a, b, c));
            if ocupado {
                continue;
            }
            triangulos.push([ia, ib, ic]);
            indices.remove(i);
            cortado = true;
            break;
        }
        if !cortado {
            break;
        }
    }
    if indices.len() == 3 {
        triangulos.push([indices[0], indices[1], indices[2]]);
    }
    triangulos
}

/// Silueta de una capa → objeto 3D PBR extruido (prisma con tapas
/// trianguladas y paredes), por la puerta de `grafo_web3d`.
pub fn objeto_3d_de_capa(
    doc: &DocumentoImagen,
    nombre_capa: Option<&str>,
    profundidad: f32,
    rugosidad: f32,
    metalicidad: f32,
) -> Result<Objeto> {
    let capa = match nombre_capa {
        Some(nombre) => doc
            .capas
            .iter()
            .find(|c| c.nombre == nombre)
            .ok_or_else(|| err(format!("imagen_web 3D: capa {nombre} no existe")))?,
        None => doc
            .capas
            .iter()
            .filter(|c| c.nombre != "fondo")
            .max_by_key(|c| c.area_px)
            .ok_or_else(|| err("imagen_web 3D: sin capa de contenido"))?,
    };
    if !(0.01..=4.0).contains(&profundidad) {
        return fallo("imagen_web 3D: profundidad fuera de 0.01..=4");
    }
    let aspecto = doc.ancho as f32 / doc.alto as f32;
    // Contorno normalizado → plano XY centrado, y hacia arriba.
    let puntos: Vec<[f32; 2]> = capa
        .contorno
        .iter()
        .map(|p| [(p[0] as f32 - 0.5) * aspecto, 0.5 - p[1] as f32])
        .collect();
    let triangulos = triangular(&puntos);
    if triangulos.is_empty() {
        return fallo("imagen_web 3D: silueta no triangulable");
    }
    let n = puntos.len();
    let color = capa.color_rgb.map(|v| v as f32 / 255.0);
    let mut vertices: Vec<[f32; 3]> = Vec::with_capacity(n * 2);
    for p in &puntos {
        vertices.push([p[0], p[1], profundidad / 2.0]);
    }
    for p in &puntos {
        vertices.push([p[0], p[1], -profundidad / 2.0]);
    }
    let colores = vec![color; n * 2];
    let mut indices: Vec<[u32; 3]> = Vec::new();
    for t in &triangulos {
        indices.push([t[0] as u32, t[1] as u32, t[2] as u32]);
        indices.push([(t[0] + n) as u32, (t[2] + n) as u32, (t[1] + n) as u32]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        indices.push([i as u32, j as u32, (j + n) as u32]);
        indices.push([i as u32, (j + n) as u32, (i + n) as u32]);
    }
    let malla = MallaExtruida {
        vertices,
        colores,
        indices,
    };
    Ok(super::grafo_web3d::objeto_desde_malla(
        &format!("imagen-web:{}", capa.nombre),
        &malla,
        rugosidad,
        metalicidad,
    ))
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use douno_edit_analysis::imagen_codigo::{render_texto_plantilla, OcrPlantilla, SinOcr};

    fn imagen_sintetica() -> (usize, usize, Vec<u8>) {
        let (w, h) = (96usize, 72usize);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let color = if (x as i32 - 68).pow(2) + (y as i32 - 36).pow(2) <= 16 * 16 {
                    [220, 40, 40]
                } else if (10..42).contains(&x) && (14..54).contains(&y) {
                    [30, 160, 90]
                } else {
                    [24, 32, 72]
                };
                rgb[(y * w + x) * 3..][..3].copy_from_slice(&color);
            }
        }
        (w, h, rgb)
    }

    fn pieza() -> PiezaImagenWeb {
        let (w, h, rgb) = imagen_sintetica();
        pieza_desde_imagen(
            &rgb,
            w,
            h,
            ConfigImagen::default(),
            16,
            4.0,
            0,
            60,
            60,
            1,
            &SinOcr,
        )
        .unwrap()
        .0
    }

    #[test]
    fn pieza_desde_imagen_valida_y_capas_journal() {
        let (w, h, rgb) = imagen_sintetica();
        let (pieza, informe) = pieza_desde_imagen(
            &rgb,
            w,
            h,
            ConfigImagen::default(),
            16,
            4.0,
            10,
            70,
            30000,
            1001,
            &SinOcr,
        )
        .unwrap();
        validar_pieza(&pieza).unwrap();
        assert!(informe.fidelidad_hibrido.ssim >= informe.fidelidad_vector.ssim);
        assert!(!motivos_de(&pieza).is_empty());
        let op = op_pieza("pieza1", &pieza).unwrap();
        assert!(matches!(
            op,
            super::super::commands::Edit::SetPrimitive { .. }
        ));
        // Capas horneadas con ids estables de capa.
        let capas = capas_de_pieza(&pieza, "pieza1", 120).unwrap();
        assert!(capas.len() >= 3, "{}", capas.len());
        assert!(capas.iter().all(|c| c.id.starts_with("panel:pieza1:")));
        assert!(capas.iter().all(|c| c.start == 10 && c.end == 70));
        // SVG con ids que no casan se rechaza al validar.
        let mut rota = pieza.clone();
        rota.svg = rota.svg.replace("id=\"fondo\"", "id=\"otro\"");
        assert!(validar_pieza(&rota).is_err());
    }

    #[test]
    fn ocr_en_la_cadena_desde_imagen() {
        let (w, h, rgb) = render_texto_plantilla("EDIT 2027", 3, [240, 240, 240], [16, 16, 24], 12);
        let (_pieza, informe) = pieza_desde_imagen(
            &rgb,
            w,
            h,
            ConfigImagen {
                max_colores: 4,
                area_minima_px: 8,
                ..Default::default()
            },
            16,
            4.0,
            0,
            30,
            60,
            1,
            &OcrPlantilla,
        )
        .unwrap();
        assert_eq!(informe.textos.len(), 1);
        assert_eq!(informe.textos[0].texto, "EDIT 2027");
        assert!(informe.layout.tipografia.is_some());
    }

    #[test]
    fn sincronizar_propaga_y_conflictos_tipados() {
        let pieza = pieza();
        let base = pieza.codigo.clone();
        let doc = documento_de(&pieza).unwrap();
        let indice = doc
            .capas
            .iter()
            .position(|c| c.color_rgb == [30, 160, 90])
            .unwrap();
        let capa = doc.capas[indice].nombre.clone();
        // Código mueve la capa; SVG la recolorea: sin conflicto.
        let mut doc_codigo = doc.clone();
        doc_codigo.capas[indice].transformacion.dx = 0.1;
        let svg_editado = pieza.svg.replacen(
            &format!(
                "fill=\"var(--paleta-{})\"",
                doc.paleta
                    .iter()
                    .position(|c| c.rgb == doc.capas[indice].color_rgb)
                    .unwrap()
            ),
            "fill=\"#FFCC00\"",
            1,
        );
        // El SVG editado debe seguir describiendo la capa: recolorear
        // vía fill directo (desde_svg lo lee).
        let resultado = sincronizar(
            &base,
            &doc_codigo.a_codigo(),
            &svg_editado,
            PoliticaConflicto::Manual,
        )
        .unwrap();
        assert!(
            resultado.conflictos.is_empty(),
            "{:?}",
            resultado.conflictos
        );
        assert_eq!(resultado.propagados.len(), 2, "{:?}", resultado.propagados);
        let fusionado = DocumentoImagen::desde_codigo(&resultado.codigo).unwrap();
        let capa_fusionada = fusionado.capas.iter().find(|c| c.nombre == capa).unwrap();
        assert_eq!(capa_fusionada.transformacion.dx, 0.1);
        assert_eq!(capa_fusionada.color_rgb, [255, 204, 0]);
        // Ambas representaciones regeneradas casan (mismo digest).
        assert_eq!(
            DocumentoImagen::desde_svg(&resultado.svg).unwrap().digest(),
            resultado.digest
        );
        // Conflicto: ambos mueven dx distinto.
        let mut doc_svg = doc.clone();
        doc_svg.capas[indice].transformacion.dx = -0.2;
        let conflicto = sincronizar(
            &base,
            &doc_codigo.a_codigo(),
            &doc_svg.a_svg(),
            PoliticaConflicto::Manual,
        )
        .unwrap();
        assert_eq!(conflicto.conflictos.len(), 1);
        assert_eq!(conflicto.conflictos[0].campo, "dx");
        let fusionado = DocumentoImagen::desde_codigo(&conflicto.codigo).unwrap();
        assert_eq!(
            fusionado
                .capas
                .iter()
                .find(|c| c.nombre == capa)
                .unwrap()
                .transformacion
                .dx,
            doc.capas[indice].transformacion.dx,
            "manual conserva base"
        );
        let resuelto = sincronizar(
            &base,
            &doc_codigo.a_codigo(),
            &doc_svg.a_svg(),
            PoliticaConflicto::SvgManda,
        )
        .unwrap();
        let fusionado = DocumentoImagen::desde_codigo(&resuelto.codigo).unwrap();
        assert_eq!(
            fusionado
                .capas
                .iter()
                .find(|c| c.nombre == capa)
                .unwrap()
                .transformacion
                .dx,
            -0.2
        );
    }

    #[test]
    fn video_racional_y_objeto_3d() {
        let mut pieza = pieza();
        // JS aislado en el SVG: mueve una capa con el reloj racional.
        let capa = documento_de(&pieza)
            .unwrap()
            .capas
            .iter()
            .find(|c| c.color_rgb == [220, 40, 40])
            .unwrap()
            .nombre
            .clone();
        pieza.svg = pieza.svg.replace(
            "</svg>",
            &format!(
                "<script type=\"text/edit-js\">nodo(\"{capa}\").traslacionX = frame * 1.5;</script></svg>"
            ),
        );
        validar_pieza(&pieza).unwrap();
        let frames = render_video(&pieza, 12).unwrap();
        assert_eq!(frames.len(), 12);
        assert!(frames.iter().all(|f| f.len() == 96 * 72 * 3));
        let distintos = frames[0]
            .iter()
            .zip(&frames[11])
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            distintos > 100,
            "el JS mueve la capa por frame: {distintos} bytes"
        );
        // 3D: silueta extruida a objeto PBR renderizable.
        let doc = documento_de(&pieza).unwrap();
        let objeto = objeto_3d_de_capa(&doc, None, 0.3, 0.5, 0.1).unwrap();
        assert!(objeto.id.starts_with("imagen-web:"));
        assert!(objeto.geometria.is_some());
        let escena = super::super::grafo_web3d::escena_de_objeto(objeto, 30);
        assert_eq!(escena.objetos.len(), 1);
    }

    #[test]
    fn plantilla_web_con_variables_y_componentes() {
        let plantilla = r##"<svg width="200" height="100"><style>:root{--acento:#ff0000}</style>
          <defs><rect id="chip" x="0" y="0" width="40" height="20" fill="var(--acento)"/></defs>
          <use id="a" href="#chip" x="10" y="10"/><use id="b" href="#chip" x="60" y="10"/>
        </svg>"##;
        let svg =
            instanciar_plantilla_svg(plantilla, &[("acento".to_string(), "#00ff00".to_string())])
                .unwrap();
        assert!(svg.contains("--acento:#00ff00"), "{svg}");
        let doc = web_ir::parsear_documento(&svg).unwrap();
        assert!(doc.buscar("a").is_some() && doc.buscar("b").is_some());
    }
}
