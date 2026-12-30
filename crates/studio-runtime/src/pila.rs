//! Pila de efectos ordenable + plantillas sin perder elementos
//! (bloque final 2026-12-28).
//!
//! La pila es el orden de los registros del journal (dentro de cada
//! etapa de composición, el orden de la pila es el orden en que se
//! montan) más las capas de color, que ya eran reordenables. Montar
//! un efecto o aplicar una plantilla nunca sustituye en silencio:
//! antes de aprobar hay un inventario de impacto firmado (qué entra,
//! qué sale, qué se conserva, qué id se remapea) y tres modos
//! explícitos —añadir, sustituir ámbito, fusionar por clase—.

use super::{Result, commands, err, key, migration, primitivas, timeline_color};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Clases únicas por ámbito: aplicar otra sustituye la anterior, así
/// que en modo añadir son conflicto declarado, no reemplazo silencioso.
pub const CLASES_UNICAS: [&str; 6] = [
    "motor",
    "entrega_nativa",
    "subtitle_track",
    "audio_cleanup",
    "style_reference",
    "corrientes",
];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ElementoPlantilla {
    pub id_origen: String,
    pub clase: String,
    pub item: Option<String>,
    pub source_sha256: Option<String>,
    pub payload: Value,
    pub motivos: Vec<String>,
    pub enabled: bool,
}

/// Plantilla de pila compartible: efectos + capas de color, firmada.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PlantillaPila {
    pub nombre: String,
    pub version: u32,
    pub elementos: Vec<ElementoPlantilla>,
    pub capas_color: Vec<timeline_color::Adjustment>,
    pub digest: String,
}

impl PlantillaPila {
    pub fn nueva(
        nombre: String,
        elementos: Vec<ElementoPlantilla>,
        capas_color: Vec<timeline_color::Adjustment>,
    ) -> Result<Self> {
        let mut p = Self {
            nombre,
            version: 1,
            elementos,
            capas_color,
            digest: String::new(),
        };
        p.digest = p.digest_calculado()?;
        p.validar()?;
        Ok(p)
    }
    pub fn digest_calculado(&self) -> Result<String> {
        key(&(
            "edit-pila-template-v1",
            &self.nombre,
            self.version,
            &self.elementos,
            &self.capas_color,
        ))
    }
    pub fn validar(&self) -> Result<()> {
        if self.version != 1
            || self.nombre.trim().is_empty()
            || self.nombre.chars().count() > 80
            || self.elementos.len() > 64
            || self.capas_color.len() > 16
            || (self.elementos.is_empty() && self.capas_color.is_empty())
        {
            return Err(err("Plantilla de pila fuera de cotas"));
        }
        if self.digest != self.digest_calculado()? {
            return Err(err(
                "Digest de plantilla de pila alterado: importa la plantilla exacta o vuelve a exportarla",
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        for e in &self.elementos {
            if !ids.insert(e.id_origen.as_str()) || e.motivos.is_empty() {
                return Err(err(
                    "Plantilla de pila con elementos duplicados o sin motivos",
                ));
            }
        }
        Ok(())
    }
    pub fn exportar(&self) -> Result<String> {
        self.validar()?;
        Ok(serde_json::to_string_pretty(self)?)
    }
    pub fn importar(texto: &str) -> Result<Self> {
        if texto.len() > 1024 * 1024 {
            return Err(err("Plantilla de pila: presupuesto 1 MiB"));
        }
        let p: Self = serde_json::from_str(texto)?;
        p.validar()?;
        Ok(p)
    }
}

/// Exporta la pila actual (o una selección por id) como plantilla.
/// Lo no seleccionado no entra; nada se pierde porque exportar no toca
/// el documento.
pub fn exportar_pila(
    d: &migration::Document,
    nombre: &str,
    seleccion: Option<&[String]>,
) -> Result<PlantillaPila> {
    let registros = primitivas::read(d)?;
    let capas = timeline_color::read(d)?;
    let elegido = |id: &str| seleccion.is_none_or(|s| s.iter().any(|x| x == id));
    if let Some(s) = seleccion {
        for id in s {
            if !registros.iter().any(|r| &r.id == id) && !capas.iter().any(|c| &c.id == id) {
                return Err(err(format!(
                    "Elemento desconocido en la selección de pila: {id}"
                )));
            }
        }
    }
    // Las capas del cuentagotas viajan con su registro: exportar la
    // capa sin el registro (o al revés) rompería la procedencia.
    let elementos: Vec<ElementoPlantilla> = registros
        .iter()
        .filter(|r| elegido(&r.id))
        .map(|r| ElementoPlantilla {
            id_origen: r.id.clone(),
            clase: r.clase.clone(),
            item: r.item.clone(),
            source_sha256: r.source_sha256.clone(),
            payload: r.payload.clone(),
            motivos: r.motivos.clone(),
            enabled: r.enabled,
        })
        .collect();
    let ids_registro: std::collections::BTreeSet<&str> =
        elementos.iter().map(|e| e.id_origen.as_str()).collect();
    let capas_color: Vec<_> = capas
        .into_iter()
        .filter(|c| {
            elegido(&c.id)
                || (ids_registro.contains(c.id.as_str())
                    && registros
                        .iter()
                        .any(|r| r.id == c.id && r.clase == "cuentagotas"))
        })
        .collect();
    PlantillaPila::nueva(nombre.into(), elementos, capas_color)
}

/// Inventario de impacto firmado antes de aplicar.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Impacto {
    pub modo: String,
    pub entran: Vec<String>,
    pub salen: Vec<String>,
    pub conservados: Vec<String>,
    pub remapeos: Vec<[String; 2]>,
    pub digest: String,
}

pub const MODOS: [&str; 3] = ["anadir", "sustituir", "fusionar"];

fn es_unica(clase: &str) -> bool {
    CLASES_UNICAS.contains(&clase)
}

/// Calcula el impacto exacto de aplicar la plantilla en el modo
/// elegido. `decisiones` solo en fusionar: clase → conservar|sustituir
/// (por defecto conservar: no se sustituye nada sin decirlo).
pub fn inventario_impacto(
    d: &migration::Document,
    plantilla: &PlantillaPila,
    modo: &str,
    prefijo: &str,
    decisiones: &BTreeMap<String, String>,
) -> Result<Impacto> {
    plantilla.validar()?;
    if !MODOS.contains(&modo)
        || prefijo.is_empty()
        || prefijo.len() > 32
        || !prefijo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(err("Pila: modo o prefijo de ids fuera de cotas"));
    }
    let registros = primitivas::read(d)?;
    let capas = timeline_color::read(d)?;
    let mut entran = Vec::new();
    let mut salen = Vec::new();
    let mut conservados = Vec::new();
    let mut remapeos = Vec::new();
    let mut n_registros = registros.len();
    let mut n_capas = capas.len();
    for e in &plantilla.elementos {
        let nuevo_id = format!("{prefijo}:{}", e.id_origen);
        if registros.iter().any(|r| r.id == nuevo_id) {
            return Err(err(format!(
                "Pila: el id remapeado {nuevo_id} ya existe; elige otro prefijo"
            )));
        }
        let conflicto: Vec<&primitivas::Registro> = registros
            .iter()
            .filter(|r| {
                (es_unica(&e.clase) && r.clase == e.clase)
                    || (!es_unica(&e.clase)
                        && !super::panel::CLASES_PANEL.contains(&e.clase.as_str())
                        && e.clase != "transition"
                        && e.clase != "morphing"
                        && r.clase == e.clase
                        && r.item == e.item)
            })
            .collect();
        if conflicto.is_empty() {
            entran.push(format!("{} ({})", nuevo_id, e.clase));
            remapeos.push([e.id_origen.clone(), nuevo_id]);
            n_registros += 1;
            continue;
        }
        match modo {
            "anadir" => {
                return Err(err(format!(
                    "Pila: «{}» ({}) ya existe en el documento y añadir no sustituye en silencio; usa sustituir o fusionar, o quita el existente",
                    conflicto[0].id, e.clase
                )));
            }
            "sustituir" => {
                for c in &conflicto {
                    salen.push(format!("{} ({})", c.id, c.clase));
                    n_registros -= 1;
                    if capas.iter().any(|a| a.id == c.id) {
                        n_capas -= 1;
                    }
                }
                entran.push(format!("{} ({})", nuevo_id, e.clase));
                remapeos.push([e.id_origen.clone(), nuevo_id]);
                n_registros += 1;
            }
            _ => {
                // fusionar
                match decisiones.get(&e.clase).map(String::as_str) {
                    None | Some("conservar") => {
                        conservados.push(format!(
                            "{} ({}) se conserva; no entra {}",
                            conflicto[0].id, e.clase, e.id_origen
                        ));
                    }
                    Some("sustituir") => {
                        for c in &conflicto {
                            salen.push(format!("{} ({})", c.id, c.clase));
                            n_registros -= 1;
                            if capas.iter().any(|a| a.id == c.id) {
                                n_capas -= 1;
                            }
                        }
                        entran.push(format!("{} ({})", nuevo_id, e.clase));
                        remapeos.push([e.id_origen.clone(), nuevo_id]);
                        n_registros += 1;
                    }
                    Some(otra) => {
                        return Err(err(format!(
                            "Pila: decisión desconocida {otra:?} para {}; usa conservar o sustituir",
                            e.clase
                        )));
                    }
                }
            }
        }
    }
    // Capas de color sueltas (sin registro cuentagotas en la plantilla).
    let ids_elementos: std::collections::BTreeSet<&str> = plantilla
        .elementos
        .iter()
        .map(|e| e.id_origen.as_str())
        .collect();
    for capa in &plantilla.capas_color {
        if ids_elementos.contains(capa.id.as_str()) {
            n_capas += 1; // viaja con su registro cuentagotas
            continue;
        }
        let nuevo_id = format!("{prefijo}:{}", capa.id);
        if capas.iter().any(|c| c.id == nuevo_id) {
            return Err(err(format!(
                "Pila: la capa remapeada {nuevo_id} ya existe; elige otro prefijo"
            )));
        }
        entran.push(format!("{nuevo_id} (capa de color «{}»)", capa.name));
        remapeos.push([capa.id.clone(), nuevo_id]);
        n_capas += 1;
    }
    if n_registros > 64 {
        return Err(err(format!(
            "Pila: aplicar dejaría {n_registros} efectos y el presupuesto es 64; quita elementos o aplica una selección"
        )));
    }
    if n_capas > 16 {
        return Err(err(format!(
            "Pila: aplicar dejaría {n_capas} capas de color y el presupuesto es 16"
        )));
    }
    let digest = key(&(
        "edit-pila-impacto-v1",
        modo,
        prefijo,
        &plantilla.digest,
        &entran,
        &salen,
        &conservados,
        &remapeos,
    ))?;
    Ok(Impacto {
        modo: modo.into(),
        entran,
        salen,
        conservados,
        remapeos,
        digest,
    })
}

/// Operaciones de una sola transacción para aplicar la plantilla con
/// el impacto firmado. Si el documento cambió desde el inventario,
/// el digest no casa y no se aplica nada.
pub fn ops_aplicar_plantilla(
    d: &migration::Document,
    plantilla: &PlantillaPila,
    modo: &str,
    prefijo: &str,
    decisiones: &BTreeMap<String, String>,
    impacto_digest: &str,
) -> Result<Vec<commands::Edit>> {
    let impacto = inventario_impacto(d, plantilla, modo, prefijo, decisiones)?;
    if impacto.digest != impacto_digest {
        return Err(err(
            "Pila: el documento cambió desde el inventario de impacto; revisa qué entra y qué sale y aprueba el inventario nuevo",
        ));
    }
    let remapeo: BTreeMap<&str, &str> = impacto
        .remapeos
        .iter()
        .map(|[a, b]| (a.as_str(), b.as_str()))
        .collect();
    let mut ops = Vec::new();
    for sale in &impacto.salen {
        let id = sale.split(' ').next().unwrap_or_default();
        ops.push(commands::Edit::RemovePrimitive { id: id.into() });
    }
    let nota = format!(
        "plantilla de pila «{}» en modo {}: entran {}, salen {}, se conservan {} (inventario {})",
        plantilla.nombre,
        modo,
        impacto.entran.len(),
        impacto.salen.len(),
        impacto.conservados.len(),
        &impacto.digest[..12]
    );
    for e in &plantilla.elementos {
        let Some(nuevo_id) = remapeo.get(e.id_origen.as_str()) else {
            continue; // conservado en fusionar: declarado en el inventario
        };
        let mut motivos = e.motivos.clone();
        motivos.push(nota.clone());
        motivos.truncate(32);
        let mut registro = primitivas::Registro::nuevo(
            (*nuevo_id).into(),
            e.clase.clone(),
            e.item.clone(),
            e.source_sha256.clone(),
            e.payload.clone(),
            motivos,
        )?;
        registro.enabled = e.enabled;
        ops.push(commands::Edit::SetPrimitive { registro });
    }
    let ids_elementos: std::collections::BTreeSet<&str> = plantilla
        .elementos
        .iter()
        .map(|e| e.id_origen.as_str())
        .collect();
    for capa in &plantilla.capas_color {
        if ids_elementos.contains(capa.id.as_str()) {
            continue; // la escribe su registro cuentagotas
        }
        let Some(nuevo_id) = remapeo.get(capa.id.as_str()) else {
            continue;
        };
        let mut capa = capa.clone();
        capa.id = (*nuevo_id).into();
        ops.push(commands::Edit::SetTimelineColor { adjustment: capa });
    }
    Ok(ops)
}

/// Vista de la pila para la superficie: orden, clase, estado.
pub fn vista(d: &migration::Document) -> Result<Value> {
    let registros = primitivas::read(d)?;
    let capas = timeline_color::read(d)?;
    Ok(serde_json::json!({
        "efectos": registros.iter().enumerate().map(|(i, r)| serde_json::json!({
            "posicion": i, "id": r.id, "clase": r.clase, "item": r.item,
            "activo": r.enabled, "motivos": r.motivos,
        })).collect::<Vec<_>>(),
        "capas_color": capas.iter().enumerate().map(|(i, c)| serde_json::json!({
            "posicion": i, "id": c.id, "nombre": c.name,
            "inicio": c.start, "fin": c.end, "activa": c.enabled,
        })).collect::<Vec<_>>(),
        "presupuesto": {"efectos": format!("{}/64", registros.len()), "capas_color": format!("{}/16", capas.len())},
    }))
}
