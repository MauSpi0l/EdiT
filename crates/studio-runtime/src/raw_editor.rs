//! RAW en el editor (paquete 3): importar una foto RAW queda
//! journalado como clase `raw_frontera` con inventario firmado,
//! QC medido y huella de la fuente; deshacer restaura el documento
//! exacto y el original nunca se toca ni se hornea en el medio.
//!
//! La decodificación vive en la frontera aislada
//! `douno-raw-frontera` (demosaic propio; contenedor RAW foto vía
//! rawler LGPL-2.1 solo dentro de ese crate). El RAW de cine
//! (BRAW/R3D/Cinema RAW Light) no entra al journal como si
//! estuviera decodificado: la operación se abstiene nombrando el
//! SDK propietario que la persona debe instalar, sin copiarlo.
//! Backend oculto: la superficie habla de foto, cámara, demosaic
//! y calidad; el detalle de frontera va en el inventario.

use super::{Result, commands, err, primitivas};
use douno_raw_frontera::{FormatoRaw, InventarioRaw};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const CLASE: &str = "raw_frontera";

/// Registro journalado de una foto RAW importada: procedencia,
/// geometría, demosaic, QC e inventario firmado. Sin píxeles: el
/// plano se vuelve a decodificar desde el original por su huella.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RegistroRaw {
    /// Id corto del formato (`cr3`, `nef`, `raf`…).
    pub formato: String,
    pub marca: String,
    pub modelo: String,
    pub ancho: u32,
    pub alto: u32,
    pub patron: String,
    pub demosaic: String,
    /// Huella SHA-256 del archivo original importado.
    pub fuente_sha256: String,
    /// Huella del RGB16 lineal producido (QC de paridad).
    pub huella_rgb16: String,
    pub saturados_pct: f64,
    pub negros_pct: f64,
    pub inventario: InventarioRaw,
}

fn digest_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Validación pura del payload (replay del journal sin tocar disco).
pub fn validar_payload(payload: &Value) -> Result<()> {
    let r: RegistroRaw = serde_json::from_value(payload.clone())?;
    let formato = FormatoRaw::TODOS
        .iter()
        .find(|f| f.id() == r.formato)
        .ok_or_else(|| err(format!("RAW: formato desconocido {:?}", r.formato)))?;
    if !formato.es_foto() {
        return Err(err(format!(
            "RAW: {} es RAW de cine y no entra al journal como foto decodificada; \
             su decodificación exige el SDK propietario instalado por la persona",
            formato.nombre_editor()
        )));
    }
    if r.marca.is_empty()
        || r.marca.len() > 128
        || r.modelo.is_empty()
        || r.modelo.len() > 128
        || r.patron.is_empty()
        || r.patron.len() > 64
        || r.demosaic.is_empty()
        || r.demosaic.len() > 128
        || !(2..=32768).contains(&r.ancho)
        || !(2..=32768).contains(&r.alto)
        || !digest_ok(&r.fuente_sha256)
        || !digest_ok(&r.huella_rgb16)
        || !(0.0..=100.0).contains(&r.saturados_pct)
        || !(0.0..=100.0).contains(&r.negros_pct)
        || r.inventario.conserva.is_empty()
        || r.inventario.transforma.is_empty()
        || r.inventario.conserva.len() > 32
        || r.inventario.transforma.len() > 32
        || r.inventario.abstiene.len() > 32
        || !r.inventario.verificar()
    {
        return Err(err(
            "RAW: registro fuera de cotas o inventario alterado; revisa la \
             importación y aprueba su inventario exacto",
        ));
    }
    Ok(())
}

pub fn motivos_de(payload: &Value) -> Vec<String> {
    let Ok(r) = serde_json::from_value::<RegistroRaw>(payload.clone()) else {
        return vec![];
    };
    let formato = FormatoRaw::TODOS
        .iter()
        .find(|f| f.id() == r.formato)
        .map(|f| f.nombre_editor())
        .unwrap_or("RAW de foto");
    vec![
        format!(
            "{formato} de {} {}, {}×{}, patrón {}",
            r.marca, r.modelo, r.ancho, r.alto, r.patron
        ),
        format!(
            "demosaic {} propio a RGB16 lineal; saturados {:.2} %, negros {:.2} %",
            r.demosaic, r.saturados_pct, r.negros_pct
        ),
        format!(
            "inventario firmado {}: conserva {}, transforma {}, se abstiene {}",
            &r.inventario.digest[..12],
            r.inventario.conserva.len(),
            r.inventario.transforma.len(),
            r.inventario.abstiene.len()
        ),
    ]
}

/// Construye la operación journalada importando una foto RAW real:
/// reconoce por contenido, decodifica con demosaic propio, mide QC
/// y firma el inventario. RAW de cine o modo no cubierto:
/// abstención nombrada y no se crea registro.
pub fn op_importar_raw(id: &str, path: &Path) -> Result<commands::Edit> {
    let foto = douno_raw_frontera::decodificar_foto(path).map_err(|e| err(e.to_string()))?;
    let fuente_sha256 = douno_media_io::hash(path)?;
    let registro = RegistroRaw {
        formato: foto.formato.id().into(),
        marca: foto.marca.clone(),
        modelo: foto.modelo.clone(),
        ancho: foto.ancho,
        alto: foto.alto,
        patron: foto.patron.clone(),
        demosaic: foto.demosaic.clone(),
        fuente_sha256,
        huella_rgb16: foto.qc.huella_rgb16.clone(),
        saturados_pct: foto.qc.saturados_pct,
        negros_pct: foto.qc.negros_pct,
        inventario: foto.inventario.clone(),
    };
    op_registro_raw(id, &registro)
}

/// Operación desde un registro ya construido (superficie panel-op).
pub fn op_registro_raw(id: &str, registro: &RegistroRaw) -> Result<commands::Edit> {
    let payload = serde_json::to_value(registro)?;
    validar_payload(&payload)?;
    let motivos = motivos_de(&payload);
    if motivos.is_empty() {
        return Err(err("RAW: sin motivos visibles no entra al journal"));
    }
    Ok(commands::Edit::SetPrimitive {
        registro: primitivas::Registro::nuevo(
            id.into(),
            CLASE.into(),
            None,
            None,
            payload,
            motivos,
        )?,
    })
}

/// Inspección para la superficie: reconocimiento, estado del SDK
/// de cine si aplica y licencias de la frontera. Sin decodificar.
pub fn inspeccionar(path: &Path) -> Value {
    match douno_raw_frontera::reconocer_path(path) {
        Some(raw) => {
            let sdk = raw.formato.sdk().map(|kind| {
                let estado = douno_raw_frontera::sdk::inspeccionar_sdk(kind, None);
                json!({
                    "sdk": kind.nombre_editor(),
                    "variable": estado.variable,
                    "carpeta_declarada": estado.carpeta,
                    "presente": estado.presente,
                    "bibliotecas": estado.bibliotecas,
                    "licencia": estado.licencia,
                    "motivo": estado.motivo,
                })
            });
            json!({
                "reconocido": true,
                "formato": raw.formato.id(),
                "nombre": raw.formato.nombre_editor(),
                "familia": if raw.formato.es_foto() { "foto" } else { "cine" },
                "marca": raw.marca,
                "modelo": raw.modelo,
                "ancho": raw.ancho,
                "alto": raw.alto,
                "evidencia": raw.evidencia,
                "detalle": raw.detalle,
                "estado": raw.estado_editor(),
                "sdk": sdk,
            })
        }
        None => json!({
            "reconocido": false,
            "estado": "el contenido no es RAW foto ni RAW de cine de esta frontera",
        }),
    }
}

/// Inventario de formatos y licencias de la frontera, derivado del
/// contrato (la superficie no copia la lista a mano).
pub fn inventario_frontera() -> Value {
    json!({
        "formatos": FormatoRaw::TODOS.iter().map(|f| json!({
            "id": f.id(),
            "nombre": f.nombre_editor(),
            "familia": if f.es_foto() { "foto" } else { "cine" },
            "sdk": f.sdk().map(|s| s.nombre_editor()),
            "variable_sdk": f.sdk().map(|s| s.variable_entorno()),
        })).collect::<Vec<_>>(),
        "frontera_foto_compilada": douno_raw_frontera::FRONTERA_FOTO_COMPILADA,
        "modos_conocidos": douno_raw_frontera::MODOS_CONOCIDOS.iter()
            .map(|(modo, estado)| json!({"modo": modo, "estado": estado}))
            .collect::<Vec<_>>(),
        "licencias": douno_raw_frontera::LICENCIAS.iter()
            .map(|(componente, licencia, nota)| json!({
                "componente": componente, "licencia": licencia, "nota": nota,
            }))
            .collect::<Vec<_>>(),
    })
}
