//! Plugins extensibles fail-closed: manifiesto con versión de API y
//! capacidades, presupuesto de fuel, pánico aislado y salida determinista.
//! Un plugin nuevo se registra en tiempo de ejecución sin tocar el núcleo.
use crate::calidad::Frame;
use crate::{Error, Resultado};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

pub const API_ACTUAL: u32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Capacidad {
    Video,
    Audio,
    Titulo,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    pub id: String,
    pub version: (u32, u32, u32),
    pub api: u32,
    pub capacidades: Vec<Capacidad>,
}

/// Presupuesto de trabajo: el plugin consume fuel por píxel/operación y
/// aborta con abstención si se agota, sin tocar el frame.
pub struct Fuel {
    restante: u64,
    usado: u64,
}

impl Fuel {
    pub fn nuevo(presupuesto: u64) -> Self {
        Fuel {
            restante: presupuesto,
            usado: 0,
        }
    }
    pub fn consumir(&mut self, n: u64) -> Resultado<()> {
        if n > self.restante {
            return Err(Error(format!(
                "fuel agotado: necesita {n}, quedan {}",
                self.restante
            )));
        }
        self.restante -= n;
        self.usado += n;
        Ok(())
    }
    pub fn usado(&self) -> u64 {
        self.usado
    }
}

pub trait Plugin {
    fn manifiesto(&self) -> Manifest;
    fn procesar(&self, frame: &mut Frame, params: &[f64], fuel: &mut Fuel) -> Resultado<()>;
}

/// Plugin de ejemplo incluido: ganancia de luma con parámetro.
pub struct Ganancia;
impl Plugin for Ganancia {
    fn manifiesto(&self) -> Manifest {
        Manifest {
            id: "edit.ganancia".into(),
            version: (1, 0, 0),
            api: API_ACTUAL,
            capacidades: vec![Capacidad::Video],
        }
    }
    fn procesar(&self, frame: &mut Frame, params: &[f64], fuel: &mut Fuel) -> Resultado<()> {
        fuel.consumir(frame.luma.len() as u64)?;
        let ganancia = params.first().copied().unwrap_or(1.0);
        if !ganancia.is_finite() || !(0.0..=8.0).contains(&ganancia) {
            return Err(Error("ganancia fuera de rango".into()));
        }
        for px in frame.luma.iter_mut() {
            *px = (*px as f64 * ganancia).clamp(0.0, 255.0) as u8;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct InformePlugin {
    pub id: String,
    pub hash_salida: u64,
    pub fuel_usado: u64,
}

#[derive(Default)]
pub struct Registro {
    plugins: HashMap<String, Box<dyn Plugin>>,
}

impl Registro {
    pub fn nuevo() -> Self {
        Registro::default()
    }
    pub fn registrar(&mut self, plugin: Box<dyn Plugin>) -> Resultado<()> {
        let manifiesto = plugin.manifiesto();
        if manifiesto.api != API_ACTUAL {
            return Err(Error(format!(
                "plugin {} usa API {} y EdiT expone {API_ACTUAL}: rechazado",
                manifiesto.id, manifiesto.api
            )));
        }
        if manifiesto.capacidades.is_empty() {
            return Err(Error(format!(
                "plugin {} sin capacidades declaradas: rechazado",
                manifiesto.id
            )));
        }
        if self.plugins.contains_key(&manifiesto.id) {
            return Err(Error(format!("plugin {} duplicado", manifiesto.id)));
        }
        self.plugins.insert(manifiesto.id, plugin);
        Ok(())
    }
    pub fn ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.plugins.keys().cloned().collect();
        ids.sort();
        ids
    }
    /// Ejecuta sobre una copia: si el plugin falla, agota fuel o entra en
    /// pánico, el frame del editor queda intacto (fail-closed).
    pub fn ejecutar(
        &self,
        id: &str,
        frame: &mut Frame,
        params: &[f64],
        presupuesto: u64,
    ) -> Resultado<InformePlugin> {
        let plugin = self
            .plugins
            .get(id)
            .ok_or_else(|| Error(format!("plugin {id} no registrado")))?;
        let mut trabajo = frame.clone();
        let mut fuel = Fuel::nuevo(presupuesto);
        let resultado = catch_unwind(AssertUnwindSafe(|| {
            plugin.procesar(&mut trabajo, params, &mut fuel)
        }));
        match resultado {
            Ok(Ok(())) => {
                let hash_salida = trabajo.hash();
                *frame = trabajo;
                Ok(InformePlugin {
                    id: id.to_string(),
                    hash_salida,
                    fuel_usado: fuel.usado(),
                })
            }
            Ok(Err(e)) => Err(e),
            Err(_) => Err(Error(format!(
                "plugin {id} entró en pánico; aislado, frame intacto"
            ))),
        }
    }
}
