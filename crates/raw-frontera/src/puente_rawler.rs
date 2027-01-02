//! Puente aislado a `rawler` (LGPL-2.1, pin `=0.8.0`).
//!
//! Este es el **único** archivo de EdiT que importa rawler y ningún
//! tipo suyo sale de aquí: entra una ruta, sale [`FotoRaw`] con
//! tipos propios. rawler solo decodifica el contenedor al plano del
//! sensor; niveles, balance, recorte, demosaic, orientación, QC e
//! inventario son propios. Aviso y vía de reenlace:
//! `third_party/rawler/NOTICE.md`.

use crate::demosaic::{self, ColorCfa, PatronCfa, PlanoSensor};
use crate::{AbstencionRaw, FotoRaw, InventarioRaw, QcRaw, ReconocimientoRaw, ResultadoRaw};
use std::path::Path;

fn color_desde_indice(i: usize) -> ColorCfa {
    match i {
        0 => ColorCfa::Rojo,
        1 | 7 => ColorCfa::Verde, // 7 = verde Fuji del X-Trans
        2 => ColorCfa::Azul,
        3 => ColorCfa::Otro('C'),
        4 => ColorCfa::Otro('M'),
        5 => ColorCfa::Otro('Y'),
        6 => ColorCfa::Otro('W'),
        _ => ColorCfa::Otro('?'),
    }
}

pub fn decodificar(path: &Path, reconocimiento: &ReconocimientoRaw) -> ResultadoRaw<FotoRaw> {
    let img = rawler::decode_file(path).map_err(|e| match e {
        rawler::RawlerError::Unsupported {
            what,
            model,
            make,
            mode,
        } => {
            let modo = if mode.trim().is_empty() {
                String::new()
            } else {
                format!(" en modo «{mode}»")
            };
            AbstencionRaw::nueva(
                "modo_no_cubierto",
                format!(
                    "{} de {make} {model}{modo}: la base medida de la frontera \
                     no cubre esta cámara o este modo ({what}); no se usa la \
                     vista previa incrustada en silencio",
                    reconocimiento.formato.nombre_editor()
                ),
                "ampliar la base medida de cámaras/modos de la frontera con \
                 material real de esta cámara y medir el demosaic propio; \
                 mientras tanto, exportar un DNG desde el fabricante",
            )
        }
        rawler::RawlerError::DecoderFailed(detalle) => AbstencionRaw::nueva(
            "contenedor_no_legible",
            format!(
                "{} no se pudo decodificar: {detalle}",
                reconocimiento.formato.nombre_editor()
            ),
            "comprobar que el archivo está completo y es de la cámara que \
             declara; no se sustituye por la vista previa",
        ),
    })?;

    if img.fuji_rotation_width.is_some() {
        return Err(AbstencionRaw::nueva(
            "sensor_rotado",
            format!(
                "{} de {} {} con sensor Fuji rotado 45°: fuera del demosaic propio",
                reconocimiento.formato.nombre_editor(),
                img.clean_make,
                img.clean_model
            ),
            "implementar la rotación 45° con medición de geometría; \
             no se entrega la imagen torcida",
        ));
    }
    let (ancho_total, alto_total) = (img.width, img.height);
    if ancho_total == 0 || alto_total == 0 || ancho_total > 32768 || alto_total > 32768 {
        return Err(AbstencionRaw::nueva(
            "geometria_invalida",
            format!("plano del sensor {ancho_total}×{alto_total} fuera de presupuesto"),
            "revisar el archivo; no se recorta en silencio",
        ));
    }
    // Recorte recomendado/activo declarado por la cámara.
    let recorte = img.crop_area.or(img.active_area).and_then(|r| {
        let (x, y, w, h) = (r.p.x, r.p.y, r.d.w, r.d.h);
        (w > 0
            && h > 0
            && x + w <= ancho_total
            && y + h <= alto_total
            && (w < ancho_total || h < alto_total))
            .then_some((x, y, w, h))
    });
    let (ox, oy, ancho, alto) = recorte.unwrap_or((0, 0, ancho_total, alto_total));

    // Muestras enteras o flotantes a f32 sin escalar.
    let datos: Vec<f32> = match &img.data {
        rawler::RawImageData::Integer(v) => v.iter().map(|x| f32::from(*x)).collect(),
        rawler::RawImageData::Float(v) => v.clone(),
    };
    let cpp = img.cpp.max(1);
    if datos.len() < ancho_total * alto_total * cpp {
        return Err(AbstencionRaw::nueva(
            "geometria_invalida",
            format!(
                "plano {ancho_total}×{alto_total}×{cpp} con {} muestras",
                datos.len()
            ),
            "revisar la decodificación del contenedor; no se rellena en silencio",
        ));
    }

    // Niveles y balance: por canal RGBE, con notas si faltan.
    let mut notas = Vec::new();
    let negro = |x: usize, y: usize, canal: usize| -> f32 {
        let bl = &img.blacklevel;
        if bl.levels.is_empty() {
            return 0.0;
        }
        let idx = if bl.width > 0 && bl.height > 0 && bl.cpp > 0 {
            ((y % bl.height) * bl.width + (x % bl.width)) * bl.cpp + canal.min(bl.cpp - 1)
        } else {
            0
        };
        bl.levels
            .get(idx)
            .or_else(|| bl.levels.first())
            .map(|r| r.as_f32())
            .unwrap_or(0.0)
    };
    let blanco = |canal: usize| -> f32 {
        let v = img
            .whitelevel
            .0
            .get(canal)
            .or_else(|| img.whitelevel.0.first())
            .copied()
            .unwrap_or(65535) as f32;
        if v > 0.0 { v } else { 65535.0 }
    };
    let wb = img.wb_coeffs;
    let verde = if wb[1].is_finite() && wb[1] > 0.0 {
        wb[1]
    } else {
        1.0
    };
    let mut ganancia = [1f32; 4];
    for (i, g) in ganancia.iter_mut().enumerate() {
        if wb[i].is_finite() && wb[i] > 0.0 {
            *g = wb[i] / verde;
        } else if i < 3 {
            notas.push(format!(
                "balance de blancos sin coeficiente válido en el canal {i}: ganancia 1 declarada"
            ));
        }
    }
    let normalizar = |valor: f32, x: usize, y: usize, canal: usize| -> f32 {
        let n = negro(x, y, canal);
        let b = blanco(canal);
        if b <= n {
            return 0.0;
        }
        ((valor - n) / (b - n) * ganancia[canal.min(3)]).clamp(0.0, 1.0)
    };

    let plano = match &img.photometric {
        rawler::rawimage::RawPhotometricInterpretation::Cfa(config) => {
            let cfa = &config.cfa;
            if cfa.width == 0 || cfa.height == 0 {
                return Err(AbstencionRaw::nueva(
                    "patron_no_cubierto",
                    "la cámara no declara patrón de sensor legible",
                    "declarar el patrón real en la base medida de la frontera",
                ));
            }
            // Patrón desplazado por el recorte, construido desde la
            // posición real de cada fotosito.
            let mut colores = Vec::with_capacity(cfa.width * cfa.height);
            for dy in 0..cfa.height {
                for dx in 0..cfa.width {
                    colores.push(color_desde_indice(cfa.color_at(oy + dy, ox + dx)));
                }
            }
            let patron = PatronCfa::nuevo(cfa.width, cfa.height, colores)?;
            let mut muestras = Vec::with_capacity(ancho * alto);
            for y in 0..alto {
                for x in 0..ancho {
                    let (gx, gy) = (ox + x, oy + y);
                    let canal = cfa.color_at(gy, gx).min(3);
                    muestras.push(normalizar(
                        datos[gy * ancho_total * cpp + gx * cpp],
                        gx,
                        gy,
                        canal,
                    ));
                }
            }
            PlanoSensor::Cfa {
                ancho: ancho as u32,
                alto: alto as u32,
                patron,
                muestras,
            }
        }
        rawler::rawimage::RawPhotometricInterpretation::LinearRaw => {
            if cpp != 3 {
                return Err(AbstencionRaw::nueva(
                    "patron_no_cubierto",
                    format!("RAW lineal con {cpp} componentes fuera del demosaic propio"),
                    "ampliar la frontera a este número de componentes con medición",
                ));
            }
            let mut muestras = Vec::with_capacity(ancho * alto * 3);
            for y in 0..alto {
                for x in 0..ancho {
                    let (gx, gy) = (ox + x, oy + y);
                    for canal in 0..3 {
                        muestras.push(normalizar(
                            datos[(gy * ancho_total + gx) * cpp + canal],
                            gx,
                            gy,
                            canal,
                        ));
                    }
                }
            }
            PlanoSensor::LinealRgb {
                ancho: ancho as u32,
                alto: alto as u32,
                muestras,
            }
        }
        rawler::rawimage::RawPhotometricInterpretation::BlackIsZero => {
            let mut muestras = Vec::with_capacity(ancho * alto);
            for y in 0..alto {
                for x in 0..ancho {
                    let (gx, gy) = (ox + x, oy + y);
                    muestras.push(normalizar(
                        datos[gy * ancho_total * cpp + gx * cpp],
                        gx,
                        gy,
                        0,
                    ));
                }
            }
            PlanoSensor::Gris {
                ancho: ancho as u32,
                alto: alto as u32,
                muestras,
            }
        }
    };

    let dem = demosaic::demosaic(&plano)?;
    let orientacion = img.orientation.to_u16();
    let (ancho_f, alto_f, rgb16) = demosaic::orientar(dem.ancho, dem.alto, &dem.rgb16, orientacion);
    if orientacion > 1 {
        notas.push(format!("orientación EXIF {orientacion} aplicada en casa"));
    }
    if recorte.is_some() {
        notas.push(format!(
            "recorte activo/recomendado de la cámara aplicado ({ancho}×{alto} \
             de {ancho_total}×{alto_total})"
        ));
    }
    let qc = QcRaw::medir(ancho_f, alto_f, &rgb16, notas);
    let inventario = InventarioRaw::nuevo(
        vec![
            format!(
                "plano del sensor {}×{} de {} {} sin tocar el original",
                ancho_total, alto_total, img.clean_make, img.clean_model
            ),
            "niveles negro/blanco y balance de blancos declarados por la cámara".into(),
        ],
        vec![
            format!("demosaic {} propio a RGB16 lineal", dem.metodo),
            "normalización negro/blanco y ganancias de balance por canal".into(),
        ],
        vec![
            "matriz de color de cámara a espacio de trabajo: aún no se aplica; \
             el RGB16 es lineal de cámara y se declara así"
                .into(),
            "reducción de ruido y enfoque de captura: no se aplican en silencio".into(),
        ],
    );
    Ok(FotoRaw {
        formato: reconocimiento.formato,
        marca: img.clean_make.clone(),
        modelo: img.clean_model.clone(),
        ancho: ancho_f,
        alto: alto_f,
        rgb16,
        patron: dem.patron,
        demosaic: dem.metodo,
        qc,
        inventario,
    })
}
