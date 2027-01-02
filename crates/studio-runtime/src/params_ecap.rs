//! Params ECAP (intención/memoria/evaluación/…) dentro del journal
//! nativo v2.
//!
//! Antes solo existían en el puente HTML (journal sesión v1,
//! `Project.params`); el MCP nativo declaraba las familias ECAP en
//! el catálogo compartido pero no las ejecutaba. Ahora el documento
//! v2 guarda el mismo mapa `domain|target|name -> ParamValue` en
//! `settings` bajo clave versionada, como mezcla/cues
//! (`_edit_mezcla_escritorio_v1`): entra por `Edit::SetParam`, se
//! valida en cada transacción/replay y undo/redo restaura el
//! documento exacto. La semántica (meta, protegidos, 3 memorias,
//! Q dim22, rev.delta) es `douno_core::ecap`, la misma del puente:
//! mismo plan -> mismos params -> misma revisión.
//!
//! Autoridad común (I-03): la entrega nativa
//! (`primitivas::opciones_nativas_interna`) consume estos params
//! con el mismo `consumir_params` del puente y los fusiona en
//! `OpcionesNativas` (dedup id+digest, conflictos abstienen
//! nombrados, recibo en `opciones.recibo_params`): lo que el
//! agente journala por `project_ecap` compone en LUMA/DOUNO igual
//! que en el puente. Los params de memoria/intención (intent,
//! memoria, eval…) siguen sin tocar el cuadro y el recibo los
//! cuenta como otros_params.
use super::{Result, err, migration};
use douno_core::ParamValue;
use douno_core::ecap::Params;
use serde_json::Value;

/// Params ECAP journalados del documento v2.
pub const ECAP_KEY: &str = "_edit_ecap_params_v1";
/// Tope de params del proyecto (el documento ya acota a 2 MiB).
pub const MAX_PARAMS: usize = 4096;

/// Params actuales del documento (vacío si nunca se journaló ECAP).
/// Un registro alterado a mano rechaza nombrado, no se reinterpreta.
pub fn params(d: &migration::Document) -> Result<Params> {
    let Some(v) = d.settings.get(ECAP_KEY) else {
        return Ok(Params::new());
    };
    let mapa: Params = serde_json::from_value(v.clone())
        .map_err(|e| err(format!("params ECAP del documento invalidos: {e}")))?;
    validar(&mapa)?;
    Ok(mapa)
}

fn validar(mapa: &Params) -> Result<()> {
    if mapa.len() > MAX_PARAMS {
        return Err(err(format!("params ECAP exceden {MAX_PARAMS} claves")));
    }
    for (clave, valor) in mapa {
        let mut it = clave.splitn(3, '|');
        let (Some(domain), Some(target), Some(name)) = (it.next(), it.next(), it.next()) else {
            return Err(err(format!("clave de param ECAP invalida: {clave}")));
        };
        douno_core::validate_param_key(domain, target, name)?;
        valor.validate(domain, name)?;
    }
    Ok(())
}

/// Validación en cada transacción/replay (desde `commands::apply`).
pub fn validar_documento(d: &migration::Document) -> Result<()> {
    params(d)?;
    Ok(())
}

/// Escribe un param (o lo borra con `None`); mapa vacío = sin clave,
/// para que los proyectos previos carguen y hasheen igual.
pub fn escribir(
    d: &mut migration::Document,
    domain: &str,
    target: &str,
    name: &str,
    value: Option<&ParamValue>,
) -> Result<()> {
    douno_core::validate_param_key(domain, target, name)?;
    if let Some(v) = value {
        v.validate(domain, name)?;
    }
    let mut mapa = params(d)?;
    let clave = douno_core::param_key(domain, target, name);
    match value {
        Some(v) => {
            mapa.insert(clave, v.clone());
        }
        None => {
            mapa.remove(&clave);
        }
    }
    validar(&mapa)?;
    let settings = d.settings.as_object_mut().ok_or("Invalid settings")?;
    if mapa.is_empty() {
        settings.remove(ECAP_KEY);
    } else {
        settings.insert(ECAP_KEY.into(), serde_json::to_value(&mapa)?);
    }
    Ok(())
}

/// Claves que cambian entre dos documentos (para el recibo).
pub fn claves_cambiadas(a: &migration::Document, b: &migration::Document) -> Vec<String> {
    let (pa, pb) = (params(a).unwrap_or_default(), params(b).unwrap_or_default());
    pa.keys()
        .chain(pb.keys())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .filter(|k| pa.get(*k) != pb.get(*k))
        .cloned()
        .collect()
}

/// JSON de un param tal como viaja en `Edit::SetParam`
/// (num|str|bool|[nums]); `None` borra.
pub fn valor_desde_json(v: Option<&Value>) -> Result<Option<ParamValue>> {
    match v {
        None => Ok(None),
        Some(v) => Ok(douno_core::ecap::param_value(v).map_err(err)?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mapa_vacio_sin_clave_y_validacion() {
        let (mut d, _) = migration::new_sequence("test").unwrap();
        assert!(params(&d).unwrap().is_empty());
        escribir(
            &mut d,
            "intent",
            "proyecto",
            "meta",
            Some(&ParamValue::Text { v: "fiesta".into() }),
        )
        .unwrap();
        assert_eq!(
            params(&d).unwrap()["intent|proyecto|meta"],
            ParamValue::Text { v: "fiesta".into() }
        );
        // Rango del contrato compartido: exposure fuera de [-8,8] rechaza.
        assert!(
            escribir(
                &mut d,
                "color",
                "proyecto",
                "exposure",
                Some(&ParamValue::Num { v: 99.0 })
            )
            .is_err()
        );
        escribir(&mut d, "intent", "proyecto", "meta", None).unwrap();
        assert!(d.settings.get(ECAP_KEY).is_none(), "vacio = sin clave");
    }
}
