//! Selector de motor de medios en el panel del editor
//! (`auto | nativo | ffmpeg | craft`).
//!
//! Superficie de Studio sobre el contrato único ya existente
//! (`douno_media_io::motor` para probe/audio/gris y
//! `douno_export::Backend::select` para exportación): este módulo no
//! decide capacidad por su cuenta, solo persiste la solicitud en el
//! journal y presenta, por material y operación, qué motor trabajaría
//! y de qué se abstiene cada uno y por qué. Pedir un motor concreto
//! nunca cae en silencio a otro; `auto` declara en el motivo por qué
//! el nativo se abstuvo cuando trabaja FFmpeg, y Craft jamás entra en
//! `auto` (opt-in explícito, ver `docs/MOTOR-NATIVO-Y-FFMPEG.md`).
//!
//! Persistencia: clase journalada única `motor` del registro de
//! primitivas (motivos visibles → digest de aprobación → commit →
//! undo/redo exactos). Reaplicar sustituye la selección anterior en
//! la misma transacción, no apila selectores. Sin registro, el estado
//! visible es `auto` declarado como tal (no un valor inventado en el
//! documento): los proyectos previos cargan igual.
use super::{Result, commands, err, migration, primitivas};
pub use douno_media_io::motor::Solicitud;
use douno_media_io::motor::{Motor, Operacion, decidir};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const CLASE: &str = "motor";
pub const ID: &str = "motor:selector";
/// Vocabulario canónico del selector, en orden de presentación.
pub const OPCIONES: [&str; 4] = ["auto", "nativo", "ffmpeg", "craft"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SeleccionMotor {
    /// Nombre canónico (`auto|nativo|ffmpeg|craft`); los alias
    /// históricos del CLI se canonicalizan al construir la op y el
    /// journal nunca guarda un alias.
    pub solicitud: String,
}

/// Descripción y abstención general de cada opción, para el
/// inspector, en lenguaje de editor. Derivada del contrato, no texto
/// fijo: las entregas salen de `PresetNativo::TODOS`, las operaciones
/// de `Operacion::TODAS` y las etiquetas de `Motor::etiqueta_editor`;
/// si el motor gana una capacidad, esta descripción la nombra sin
/// tocarla aquí (P-INT-02, hallazgo 4 de la auditoría de paridad).
/// El detalle por material sale de `decidir`/`Backend::decidir`.
pub fn descripcion(nombre: &str) -> (String, String) {
    let entregas = douno_export::PresetNativo::TODOS
        .iter()
        .map(|p| p.nombre_producto())
        .collect::<Vec<_>>()
        .join(", ");
    let nuestro = Motor::Nativo.etiqueta_editor().to_lowercase();
    match nombre {
        "auto" => (
            format!(
                "No tienes que elegir: trabaja {nuestro} siempre que cubra tu material, y la compatibilidad solo aparece donde aún no llegamos, dicha en voz alta. El puente local nunca entra solo."
            ),
            "Cada material declara quién lo procesa y por qué; nada cambia de manos en silencio.".into(),
        ),
        "nativo" => (
            format!("Dentro del editor: reconocer, medir y entregar {entregas}."),
            "Fuera de la tabla medida se abstiene diciendo el motivo; la compatibilidad solo entra declarada.".into(),
        ),
        "ffmpeg" => (
            "Compatibilidad para el material y la entrega comprimida de cámara, solo donde el nuestro aún no llega.".into(),
            "No entrega el máster de archivo ni las imágenes por cuadro: eso lo hace el nuestro; si falta, se dice en vez de sustituirlo.".into(),
        ),
        "craft" => (
            format!(
                "Un puente local que activas tú, solo para {}: el resto de las {} operaciones de material no pasan por él.",
                Operacion::AudioMono48.descripcion_editor(),
                Operacion::TODAS.len()
            ),
            "Sin puente configurado se abstiene y lo dice; nunca entra otro en su lugar.".into(),
        ),
        _ => (String::new(), String::new()),
    }
}

fn canonica(texto: &str) -> Result<Solicitud> {
    Solicitud::parse(texto).map_err(|e| err(e.to_string()))
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let s: SeleccionMotor = serde_json::from_value(payload.clone())?;
    if !OPCIONES.contains(&s.solicitud.as_str()) {
        return Err(err(format!(
            "Selector de motor: solicitud no canónica {:?}; usa auto, nativo, ffmpeg o craft",
            s.solicitud
        )));
    }
    Ok(())
}

pub fn motivos_de(payload: &Value) -> Vec<String> {
    let Ok(s) = serde_json::from_value::<SeleccionMotor>(payload.clone()) else {
        return vec![];
    };
    let (desc, abst) = descripcion(&s.solicitud);
    if desc.is_empty() {
        return vec![];
    }
    // Presupuesto de motivo (280): la descripción crece con cada
    // entrega del contrato, así que se parte en trozos por comas en
    // vez de truncar nombres o subir el límite.
    let mut motivos = Vec::new();
    let mut actual = format!("motor de medios: {} — ", s.solicitud);
    for parte in desc.split(", ") {
        let candidato = if actual.ends_with("— ") {
            format!("{actual}{parte}")
        } else {
            format!("{actual}, {parte}")
        };
        if candidato.chars().count() > 280 && !actual.ends_with("— ") {
            motivos.push(actual);
            actual = format!("motor de medios (sigue): {parte}");
        } else {
            actual = candidato;
        }
    }
    motivos.push(actual);
    motivos.push(format!("abstención declarada: {abst}"));
    motivos.push(
        "sin fallback silencioso: pedir un motor concreto o trabaja ese motor o se abstiene con motivo; undo restaura la selección anterior exacta".into(),
    );
    motivos
}

/// Op journalada del selector. Acepta los alias históricos y guarda el
/// nombre canónico; un motor desconocido se abstiene aquí, no entra al
/// journal.
pub fn op_motor(solicitud: &str) -> Result<commands::Edit> {
    let nombre = canonica(solicitud)?.nombre();
    let payload = serde_json::to_value(SeleccionMotor {
        solicitud: nombre.into(),
    })?;
    validar_payload(&payload)?;
    let motivos = motivos_de(&payload);
    if motivos.is_empty() {
        return Err(err(
            "Selector de motor: sin motivos visibles no entra al journal",
        ));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            ID.into(),
            CLASE.into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Estado visible del selector en un documento.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EstadoMotor {
    pub solicitud: Solicitud,
    /// `true` si viene de un registro journalado; `false` = `auto` por
    /// ausencia de registro (proyecto previo o nunca tocado).
    pub journalado: bool,
    pub digest: Option<String>,
}

pub fn estado(d: &migration::Document) -> Result<EstadoMotor> {
    let registros = primitivas::read(d)?;
    let mut hallado: Option<&primitivas::Registro> = None;
    for r in registros.iter().filter(|r| r.clase == CLASE) {
        if hallado.is_some() {
            return Err(err(
                "Selector de motor duplicado en el journal: reaplica una selección para dejar una sola",
            ));
        }
        hallado = Some(r);
    }
    match hallado {
        None => Ok(EstadoMotor {
            solicitud: Solicitud::Auto,
            journalado: false,
            digest: None,
        }),
        Some(r) => {
            validar_payload(&r.payload)?;
            let s: SeleccionMotor = serde_json::from_value(r.payload.clone())?;
            Ok(EstadoMotor {
                solicitud: canonica(&s.solicitud)?,
                journalado: true,
                digest: Some(r.digest.clone()),
            })
        }
    }
}

/// Material del documento (assets de la secuencia) como
/// (etiqueta visible, ruta), en orden estable por identidad.
pub fn materiales(d: &migration::Document) -> Vec<(String, PathBuf)> {
    d.sequence
        .assets
        .values()
        .map(|a| {
            let ruta = PathBuf::from(&a.path);
            let etiqueta = ruta
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| a.path.clone());
            (etiqueta, ruta)
        })
        .collect()
}

/// Una fila de la tabla de abstenciones: para este material y esta
/// operación, con la solicitud vigente, qué motor trabajaría o de qué
/// se abstiene y por qué. Sale del contrato existente, sin duplicarlo.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct FilaMotor {
    pub material: String,
    pub operacion: String,
    /// Motor que trabajaría; `None` = abstención declarada.
    pub motor: Option<String>,
    pub motivo: String,
    /// `true` si en `auto` trabaja FFmpeg como excepción declarada
    /// de la frontera (el nuestro no llega ahí todavía).
    pub excepcion: bool,
}

pub fn filas(solicitud: Solicitud, materiales: &[(String, PathBuf)]) -> Vec<FilaMotor> {
    let mut filas = Vec::new();
    for (etiqueta, ruta) in materiales {
        // Todas las operaciones del contrato, no un subconjunto
        // copiado: una operación nueva aparece aquí sin tocar esto.
        for op in Operacion::TODAS {
            // Material ausente o ruta relativa sin resolver: abstención
            // declarada, no un falso juicio de perfil sobre un archivo
            // que no se pudo leer.
            if !ruta.is_file() {
                filas.push(FilaMotor {
                    material: etiqueta.clone(),
                    operacion: op.nombre().into(),
                    motor: None,
                    motivo: format!(
                        "material no localizado en {}: no se decide capacidad sobre un archivo ausente",
                        ruta.display()
                    ),
                    excepcion: false,
                });
                continue;
            }
            filas.push(match decidir(op, ruta, solicitud) {
                Ok(d) => FilaMotor {
                    material: etiqueta.clone(),
                    operacion: op.nombre().into(),
                    motor: Some(d.motor.nombre().into()),
                    motivo: d.motivo,
                    excepcion: d.excepcion,
                },
                Err(a) => FilaMotor {
                    material: etiqueta.clone(),
                    operacion: op.nombre().into(),
                    motor: None,
                    motivo: a.motivo,
                    excepcion: false,
                },
            });
        }
    }
    // Exportación: mismo vocabulario, decisión de `Backend::select`.
    for salida in ["salida.y4m", "salida.mp4"] {
        filas.push(
            match douno_export::Backend::decidir(Path::new(salida), solicitud.nombre()) {
                Ok(d) => FilaMotor {
                    material: format!("exportación {salida}"),
                    operacion: "exportar".into(),
                    motor: Some(d.backend.nombre().into()),
                    motivo: d.motivo,
                    excepcion: d.excepcion,
                },
                Err(e) => FilaMotor {
                    material: format!("exportación {salida}"),
                    operacion: "exportar".into(),
                    motor: None,
                    motivo: e.to_string(),
                    excepcion: false,
                },
            },
        );
    }
    // Presets de entrega nativa: visibles en el inspector con su
    // estado según el motor pedido; con ffmpeg/craft se abstienen
    // nombrando que el preset es ruta nativa (sin fallback).
    for preset in douno_export::PresetNativo::TODOS {
        let (motor, motivo) = match solicitud {
            Solicitud::Auto | Solicitud::Solo(Motor::Nativo) => (
                Some("nativo".to_string()),
                format!(
                    "preset {}: {} con loudness propio y QC sobre el archivo (journal entrega_nativa)",
                    preset.nombre(),
                    preset.descripcion()
                ),
            ),
            otro => (
                None,
                format!(
                    "preset {} es entrega del motor nativo; con {} pedido se abstiene en vez de sustituirlo — pide auto/nativo o la entrega FFmpeg",
                    preset.nombre(),
                    otro.nombre()
                ),
            ),
        };
        filas.push(FilaMotor {
            material: format!("entrega: {}", preset.nombre_producto()),
            operacion: "exportar".into(),
            motor,
            motivo,
            excepcion: false,
        });
    }
    filas
}

/// Medición visible por material, en lenguaje de editor (P-INT-03):
/// duración, geometría/cuadros o canales, y volumen medido cuando el
/// material es sonido dentro del perfil. Sale de `probe_nativo` y de
/// la medición de volumen propia; lo que no se puede medir se dice
/// (cabecera sola, material ausente, demasiado largo para medir en
/// el inspector), nunca se estima en silencio. El detalle numérico
/// completo va en `detalle`, para el inspector avanzado.
pub fn medicion(materiales: &[(String, PathBuf)]) -> Vec<Value> {
    // Medir volumen decodifica el sonido: en el inspector se acota y
    // se declara el acote en vez de colgar la superficie.
    const MAX_SEGUNDOS_VOLUMEN: u64 = 600;
    materiales
        .iter()
        .map(|(etiqueta, ruta)| {
            if !ruta.is_file() {
                return json!({
                    "material": etiqueta,
                    "resumen": "material no localizado: no se mide lo que no se puede leer",
                    "detalle": {"localizado": false},
                });
            }
            match douno_media_io::motor::probe_nativo(ruta) {
                Err(a) => json!({
                    "material": etiqueta,
                    "resumen": format!("sin medición propia: {}", a.motivo),
                    "detalle": {"localizado": true, "medible": false},
                }),
                Ok(p) => {
                    let segundos = p.duracion_muestras as f64 / 48_000.0;
                    let mut partes = vec![format!("{segundos:.1} s")];
                    if let (Some(w), Some(h)) = (p.ancho, p.alto) {
                        partes.push(format!("{w}×{h}"));
                    }
                    if let (Some(n), Some(d)) = (p.fps_num, p.fps_den)
                        && d > 0
                    {
                        partes.push(format!("{:.2} cuadros/s", n as f64 / d as f64));
                    }
                    if let Some(cuadros) = p.cuadros {
                        partes.push(format!("{cuadros} cuadros"));
                    }
                    if let Some(canales) = p.canales {
                        partes.push(match canales {
                            1 => "mono".into(),
                            2 => "estéreo".into(),
                            n => format!("{n} canales"),
                        });
                    }
                    let mut volumen = Value::Null;
                    if p.formato == "wav-pcm16" {
                        if p.duracion_muestras > MAX_SEGUNDOS_VOLUMEN * 48_000 {
                            partes.push(format!(
                                "volumen sin medir en el inspector (más de {MAX_SEGUNDOS_VOLUMEN} s): se mide al entregar"
                            ));
                        } else if let Ok(pcm) = douno_media_io::native::read_wav48(ruta) {
                            let m = douno_export::loudness::medir_loudness(
                                &pcm,
                                p.duracion_muestras as usize,
                            );
                            match (m.integrada_lufs, m.true_peak_dbtp) {
                                (Some(lufs), Some(pico)) => partes.push(format!(
                                    "volumen {lufs:.1} LUFS · pico {pico:.1} dB"
                                )),
                                _ => partes
                                    .push("volumen bajo el suelo de medición (silencio o casi)".into()),
                            }
                            volumen = json!({
                                "integrada_lufs": m.integrada_lufs,
                                "true_peak_dbtp": m.true_peak_dbtp,
                                "pico_muestra_dbfs": m.pico_muestra_dbfs,
                                "muestras": m.muestras,
                                "canales": m.canales,
                            });
                        }
                    }
                    if p.solo_cabecera {
                        partes.push(
                            "solo se ha leído la cabecera: imagen y sonido aún no se miden aquí"
                                .into(),
                        );
                    }
                    json!({
                        "material": etiqueta,
                        "resumen": partes.join(" · "),
                        "detalle": {
                            "localizado": true,
                            "medible": true,
                            "formato": p.formato,
                            "duracion_s": segundos,
                            "ancho": p.ancho, "alto": p.alto,
                            "fps": [p.fps_num, p.fps_den],
                            "cuadros": p.cuadros,
                            "canales": p.canales,
                            "solo_cabecera": p.solo_cabecera,
                            "volumen": volumen,
                        },
                    })
                }
            }
        })
        .collect()
}

/// Vista completa del selector (inspector, CLI `panel-motor` y pruebas
/// de superficie comparten esta única fuente).
pub fn vista(d: &migration::Document) -> Result<Value> {
    let estado = estado(d)?;
    let materiales = materiales(d);
    let filas = filas(estado.solicitud, &materiales);
    let excepciones = filas.iter().filter(|f| f.excepcion).count();
    Ok(json!({
        "selector": "Motor de medios",
        "marca": "douno · BY MAUCHRYS",
        "solicitud": estado.solicitud.nombre(),
        "journalado": estado.journalado,
        "digest": estado.digest,
        "opciones": OPCIONES.iter().map(|nombre| {
            let (desc, abst) = descripcion(nombre);
            // Etiqueta principal en lenguaje de editor; el nombre
            // canónico es detalle técnico (journal/CLI).
            let etiqueta = Motor::TODOS.iter()
                .find(|m| m.nombre() == *nombre)
                .map(|m| m.etiqueta_editor())
                .unwrap_or("Automático");
            json!({
                "nombre": nombre,
                "etiqueta": etiqueta,
                "seleccionada": *nombre == estado.solicitud.nombre(),
                "descripcion": desc,
                "abstencion": abst,
            })
        }).collect::<Vec<_>>(),
        "operaciones": Operacion::TODAS.iter().map(|op| json!({
            "operacion": op.nombre(),
            "descripcion": op.descripcion_editor(),
        })).collect::<Vec<_>>(),
        "materiales": materiales.iter().map(|(etiqueta, ruta)| json!({
            "etiqueta": etiqueta, "ruta": ruta.display().to_string(),
        })).collect::<Vec<_>>(),
        "medicion": medicion(&materiales),
        "filas": filas,
        "por_defecto": "nativo",
        "excepciones_declaradas": excepciones,
        "sin_fallback_silencioso": true,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn temp(nombre: &str, bytes: &[u8]) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "panel-motor-{}-{}-{nombre}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn wav() -> Vec<u8> {
        let pcm = douno_media_io::native::Pcm {
            channels: 2,
            data: vec![16384, -16384, 0, 0],
        };
        let mut bytes = Cursor::new(Vec::new());
        douno_media_io::native::write_wav(&mut bytes, &pcm, 2).unwrap();
        bytes.into_inner()
    }

    #[test]
    fn op_canonica_y_abstencion_de_desconocido() {
        for (pedido, canonico) in [
            ("auto", "auto"),
            ("nativo", "nativo"),
            ("native", "nativo"),
            ("external", "ffmpeg"),
            ("craft", "craft"),
        ] {
            let commands::Edit::SetPrimitive { registro } = op_motor(pedido).unwrap() else {
                panic!("op del selector")
            };
            assert_eq!(registro.clase, CLASE);
            assert_eq!(registro.payload["solicitud"], canonico);
            assert!(registro.motivos.iter().all(|m| m.chars().count() <= 280));
        }
        assert!(op_motor("gpu").is_err());
        // El journal no guarda alias: payload no canónico rechaza.
        assert!(validar_payload(&json!({"solicitud": "native"})).is_err());
        assert!(validar_payload(&json!({"solicitud": "nativo", "extra": 1})).is_err());
    }

    #[test]
    fn filas_por_motor_y_contenido_sin_fallback() {
        let musica = temp("musica.wav", &wav());
        let camara = temp(
            "camara.mp4",
            b"\0\0\0\x18ftypisom\0\0\0\0isommp42\0\0\0\x08free",
        );
        let materiales = vec![
            ("musica.wav".into(), musica.clone()),
            ("camara.mp4".into(), camara.clone()),
        ];
        let fila = |filas: &[FilaMotor], material: &str, op: &str| {
            filas
                .iter()
                .find(|f| f.material == material && f.operacion == op)
                .unwrap()
                .clone()
        };
        // auto: nativo en perfil, FFmpeg fuera declarando la abstención.
        let f = filas(Solicitud::Auto, &materiales);
        assert_eq!(
            fila(&f, "musica.wav", "audio").motor.as_deref(),
            Some("nativo")
        );
        let auto_mp4 = fila(&f, "camara.mp4", "audio");
        assert_eq!(auto_mp4.motor.as_deref(), Some("ffmpeg"));
        assert!(auto_mp4.excepcion, "auto sobre MP4 debe declarar excepción");
        assert!(
            auto_mp4.motivo.contains("excepción declarada"),
            "{}",
            auto_mp4.motivo
        );
        assert!(!fila(&f, "musica.wav", "audio").excepcion);
        // Exportar .mp4 en auto ya es distribución propia: sin excepción.
        assert!(!fila(&f, "exportación salida.mp4", "exportar").excepcion);
        assert_eq!(
            fila(&f, "exportación salida.mp4", "exportar").motor.as_deref(),
            Some("nativo")
        );
        assert!(!fila(&f, "exportación salida.y4m", "exportar").excepcion);
        // nativo pedido sobre MP4: abstención, nunca FFmpeg en silencio.
        let f = filas(
            Solicitud::Solo(douno_media_io::motor::Motor::Nativo),
            &materiales,
        );
        let nativo_mp4 = fila(&f, "camara.mp4", "audio");
        assert_eq!(nativo_mp4.motor, None);
        assert!(
            nativo_mp4.motivo.contains("fuera de la tabla medida"),
            "{}",
            nativo_mp4.motivo
        );
        assert_eq!(
            fila(&f, "exportación salida.y4m", "exportar")
                .motor
                .as_deref(),
            Some("nativo")
        );
        // MP4 al motor propio: máster sin comprimir (preset), ya
        // no abstención; y las filas de entrega lo declaran.
        assert_eq!(
            fila(&f, "exportación salida.mp4", "exportar")
                .motor
                .as_deref(),
            Some("nativo")
        );
        assert_eq!(
            fila(&f, "entrega: MP4 máster sin comprimir", "exportar")
                .motor
                .as_deref(),
            Some("nativo")
        );
        // ffmpeg pedido: trabaja FFmpeg; la salida Y4M se abstiene.
        let f = filas(
            Solicitud::Solo(douno_media_io::motor::Motor::Ffmpeg),
            &materiales,
        );
        assert_eq!(
            fila(&f, "camara.mp4", "audio").motor.as_deref(),
            Some("ffmpeg")
        );
        assert_eq!(
            fila(&f, "exportación salida.mp4", "exportar")
                .motor
                .as_deref(),
            Some("ffmpeg")
        );
        assert_eq!(fila(&f, "exportación salida.y4m", "exportar").motor, None);
        // craft sin binario (o con él, fuera de contrato en probe/export):
        // abstención declarada, jamás otro motor.
        let f = filas(
            Solicitud::Solo(douno_media_io::motor::Motor::Craft),
            &materiales,
        );
        assert_eq!(fila(&f, "musica.wav", "probe").motor, None);
        assert_eq!(fila(&f, "exportación salida.mp4", "exportar").motor, None);
        for p in [musica, camara] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn descripcion_derivada_del_contrato_y_sin_jerga() {
        // La descripción nombra cada entrega del contrato: si un
        // preset nuevo entra en TODOS y no aparece aquí, deriva.
        let (desc, abst) = descripcion("nativo");
        for preset in douno_export::PresetNativo::TODOS {
            assert!(
                desc.contains(preset.nombre_producto()),
                "descripción sin {}: {desc}",
                preset.nombre_producto()
            );
        }
        for nombre in OPCIONES {
            let (desc, abst) = descripcion(nombre);
            assert!(!desc.is_empty() && !abst.is_empty(), "{nombre}");
            let principal = format!("{desc} {abst}").to_lowercase();
            for jerga in ["ffmpeg", "backend", "digest", "journal", "sowt", "muxer", "craft"] {
                assert!(!principal.contains(jerga), "jerga {jerga} en {nombre}");
            }
            // Los motivos journalados caben en el presupuesto: la
            // descripción del inspector puede crecer con el contrato,
            // motivos_de la parte en trozos ≤280 sin truncar nombres.
            let motivos = motivos_de(&json!({"solicitud": nombre}));
            assert!(!motivos.is_empty(), "{nombre} sin motivos");
            for motivo in &motivos {
                assert!(
                    motivo.chars().count() <= 280,
                    "motivo de {nombre} fuera de presupuesto: {motivo}"
                );
            }
            if nombre == "nativo" {
                let unidos = motivos.join(" ");
                for preset in douno_export::PresetNativo::TODOS {
                    assert!(unidos.contains(preset.nombre_producto()));
                }
            }
        }
        assert!(abst.contains("compatibilidad"));
    }

    #[test]
    fn medicion_visible_en_lenguaje_de_editor() {
        // Un segundo de tono estéreo: bloque completo de medición.
        let pcm = douno_media_io::native::Pcm {
            channels: 2,
            data: (0..48_000)
                .flat_map(|i| {
                    let v = (i as f64 * 440.0 * std::f64::consts::TAU / 48_000.0).sin();
                    let s = (v * 16_384.0) as i16;
                    [s, s]
                })
                .collect(),
        };
        let mut bytes = Cursor::new(Vec::new());
        douno_media_io::native::write_wav(&mut bytes, &pcm, 48_000).unwrap();
        let musica = temp("medicion.wav", &bytes.into_inner());
        let ausente = musica.with_file_name("no-existe.wav");
        let m = medicion(&[
            ("musica.wav".into(), musica.clone()),
            ("no-existe.wav".into(), ausente),
        ]);
        let resumen = m[0]["resumen"].as_str().unwrap();
        assert!(resumen.contains("estéreo"), "{resumen}");
        assert!(resumen.contains("LUFS"), "{resumen}");
        assert_eq!(m[0]["detalle"]["formato"], "wav-pcm16");
        assert!(m[0]["detalle"]["volumen"]["integrada_lufs"].is_number());
        assert!(
            m[1]["resumen"].as_str().unwrap().contains("no localizado"),
            "{}",
            m[1]["resumen"]
        );
        // Filas: una por operación del contrato y material.
        let f = filas(Solicitud::Auto, &[("musica.wav".into(), musica.clone())]);
        for op in Operacion::TODAS {
            assert!(
                f.iter()
                    .any(|fila| fila.material == "musica.wav" && fila.operacion == op.nombre()),
                "sin fila de {}",
                op.nombre()
            );
        }
        std::fs::remove_file(musica).unwrap();
    }

    #[test]
    fn estado_sin_registro_es_auto_declarado() {
        let (doc, _) = migration::new_sequence("test").unwrap();
        let e = estado(&doc).unwrap();
        assert_eq!(e.solicitud, Solicitud::Auto);
        assert!(!e.journalado);
        let v = vista(&doc).unwrap();
        assert_eq!(v["solicitud"], "auto");
        assert_eq!(v["opciones"].as_array().unwrap().len(), 4);
        assert!(
            v["filas"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["operacion"] == "exportar")
        );
    }
}
