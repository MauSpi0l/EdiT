//! Efecto plugin WASM journalado y en entrega.
//!
//! Antes el plugin solo vivía en la vista nodal (control sin
//! persistencia): se aplicaba a la vista y no entraba al montaje ni
//! a la entrega. Ahora es una clase del journal (`plugin_wasm`,
//! multi-instancia como `splats`): el payload guarda el módulo
//! acotado en hexadecimal, su nombre y su rango de cuadros; se
//! valida con el cargador aislado al aprobar (imports, memoria,
//! opcodes y export fuera del subconjunto abstienen nombrados) y se
//! ejecuta por cuadro como etapa final del render de secuencia y de
//! la entrega nativa, con fuel determinista y cuadro intacto si hay
//! trap. Undo/redo exacto por el journal, como el resto de clases.

use super::*;
use douno_linear_render::capas_secuencia::{CapaPluginWasm, codificar_hex};

/// Payload de la clase `plugin_wasm`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PiezaPluginWasm {
    pub start: u64,
    pub end: u64,
    pub nombre: String,
    /// Módulo WASM en hexadecimal (≤ 1 MiB).
    pub modulo_hex: String,
    /// Fuel por byte aplicado (1..=4096). Defecto 64.
    #[serde(default = "fuel_defecto")]
    pub fuel_por_byte: u64,
}

fn fuel_defecto() -> u64 {
    douno_linear_render::capas_secuencia::FUEL_POR_BYTE_DEFECTO
}

impl PiezaPluginWasm {
    pub fn desde_bytes(nombre: &str, start: u64, end: u64, modulo: &[u8]) -> Self {
        Self {
            start,
            end,
            nombre: nombre.into(),
            modulo_hex: codificar_hex(modulo),
            fuel_por_byte: fuel_defecto(),
        }
    }
    pub fn capa(&self) -> CapaPluginWasm {
        CapaPluginWasm {
            start: self.start,
            end: self.end,
            nombre: self.nombre.clone(),
            modulo_hex: self.modulo_hex.clone(),
            fuel_por_byte: self.fuel_por_byte,
        }
    }
}

pub fn validar_pieza(p: &PiezaPluginWasm) -> Result<()> {
    // El cargador aislado decide: módulo inválido = abstención
    // nombrada al aprobar, nunca un efecto que falla en entrega.
    p.capa().validate()
}

pub fn validar_payload(payload: &Value) -> Result<()> {
    let p: PiezaPluginWasm = serde_json::from_value(payload.clone())?;
    validar_pieza(&p)
}

pub fn motivos_de(p: &PiezaPluginWasm) -> Vec<String> {
    let bytes = p.modulo_hex.len() / 2;
    vec![format!(
        "Efecto plugin aislado «{}» ({} B) en cuadros {}..{}: sin acceso a archivos ni red, \
         memoria y cálculo acotados (fuel {} por byte), determinista en revisión y entrega; \
         si falla, el cuadro queda intacto y se abstiene nombrándolo",
        p.nombre, bytes, p.start, p.end, p.fuel_por_byte
    )]
}

/// Operación del journal para la pieza (panel-op plugin_wasm).
pub fn op_plugin_wasm(id: &str, p: &PiezaPluginWasm) -> Result<commands::Edit> {
    crate::panel::op_registro(id, "plugin_wasm", serde_json::to_value(p)?)
}

/// Capas ejecutables de los registros activos, en orden de pila.
/// Rango fuera de la secuencia abstiene nombrando la pieza.
pub fn capas_de_registros(
    registros: &[primitivas::Registro],
    frames: u64,
) -> Result<Vec<CapaPluginWasm>> {
    let mut capas = Vec::new();
    for r in registros
        .iter()
        .filter(|r| r.enabled && r.clase == "plugin_wasm")
    {
        let p: PiezaPluginWasm = serde_json::from_value(r.payload.clone())?;
        validar_pieza(&p)?;
        if p.end > frames {
            return Err(err(format!(
                "Plugin «{}» fuera de la secuencia ({} > {} cuadros)",
                p.nombre, p.end, frames
            )));
        }
        capas.push(p.capa());
    }
    if capas.len() > 8 {
        return Err(err("Presupuesto de plugins WASM simultáneos: 8"));
    }
    Ok(capas)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieza() -> PiezaPluginWasm {
        PiezaPluginWasm::desde_bytes(
            "inversor",
            0,
            60,
            &douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo(),
        )
    }

    #[test]
    fn pieza_valida_y_modulo_invalido_abstiene_nombrado() {
        validar_pieza(&pieza()).unwrap();
        let mut mala = pieza();
        mala.modulo_hex = "00ff".into();
        let error = validar_pieza(&mala).unwrap_err().to_string();
        assert!(error.contains("abstención"), "{error}");
        // Con imports también abstiene al aprobar (aislamiento).
        let mut con_import = douno_estabilidad::wasm_plugin::modulo_inversor_ejemplo();
        con_import[8] = 2; // primera sección pasa a ser imports
        let mala2 = PiezaPluginWasm::desde_bytes("con-import", 0, 60, &con_import);
        assert!(validar_pieza(&mala2).is_err());
    }

    #[test]
    fn plugin_e2e_journal_capa_y_deshacer_exacto() {
        let dir = std::env::temp_dir().join(format!(
            "edit-plugin-e2e-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("journal");
        commands::create(&journal, "test").unwrap();
        let vista = commands::view(&journal).unwrap();
        let hash_inicial = vista.status.document_sha256.clone();
        let solicitud = commands::Request {
            expected_revision: vista.status.revision,
            request_id: "plugin-e2e".into(),
            change: commands::Action::Edit {
                ops: vec![op_plugin_wasm("plugin:1", &pieza()).unwrap()],
            },
        };
        commands::preview(&journal, &solicitud).unwrap();
        commands::commit(&journal, solicitud).unwrap();
        let vista = commands::view(&journal).unwrap();
        let hash_con_plugin = vista.status.document_sha256.clone();
        let registros = primitivas::read(&vista.document).unwrap();
        assert_eq!(registros.len(), 1);
        let capas = capas_de_registros(&registros, 90).unwrap();
        assert_eq!(capas.len(), 1);
        assert!(
            capas_de_registros(&registros, 30).is_err(),
            "fuera de secuencia abstiene"
        );
        // La capa ejecuta sobre el lienzo (entrega): invierte.
        let plugin = capas[0].cargar().unwrap();
        let mut lienzo = vec![
            douno_linear_render::compositor::Pixel {
                rgb: [1.0, 0.0, 0.0],
                a: 1.0
            };
            16
        ];
        capas[0].aplicar(&plugin, &mut lienzo).unwrap();
        assert!(lienzo[0].rgb[0] < 0.01 && lienzo[0].rgb[1] > 0.99);
        // Undo retira la pieza y restaura el documento exacto; redo vuelve.
        let deshacer = commands::Request {
            expected_revision: vista.status.revision,
            request_id: "plugin-e2e-undo".into(),
            change: commands::Action::Undo,
        };
        commands::commit(&journal, deshacer).unwrap();
        let vista = commands::view(&journal).unwrap();
        assert!(primitivas::read(&vista.document).unwrap().is_empty());
        assert_eq!(vista.status.document_sha256, hash_inicial);
        let rehacer = commands::Request {
            expected_revision: vista.status.revision,
            request_id: "plugin-e2e-redo".into(),
            change: commands::Action::Redo,
        };
        commands::commit(&journal, rehacer).unwrap();
        let vista = commands::view(&journal).unwrap();
        assert_eq!(vista.status.document_sha256, hash_con_plugin);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
