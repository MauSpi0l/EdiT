//! Persistencia de señales y enlaces del proyecto. El replay valida el grafo
//! con las mismas reglas del editor antes de admitirlo en el documento.
use crate::{Result, commands::Edit, primitivas::Registro};
pub use douno_nucleos::grafo_creativo::{
    Arista, GrafoCreativo, Nodo, catalogo_acoplamientos, grafo_canonico, plantilla,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Documento {
    pub version: u32,
    #[serde(default)]
    pub modular_luces: bool,
    pub nodos: Vec<Nodo>,
    pub aristas: Vec<Arista>,
}

impl From<&GrafoCreativo> for Documento {
    fn from(g: &GrafoCreativo) -> Self {
        Self {
            version: 1,
            modular_luces: false,
            nodos: g.nodos().to_vec(),
            aristas: g.aristas().to_vec(),
        }
    }
}

impl Documento {
    pub fn reconstruir(&self) -> Result<GrafoCreativo> {
        if self.version != 1 || self.nodos.is_empty() {
            return Err("Grafo vacío o versión incompatible".into());
        }
        let mut g = GrafoCreativo::nuevo();
        for n in &self.nodos {
            g.agregar_nodo(n.clone())?;
        }
        for a in &self.aristas {
            g.conectar_con_desplazamiento(
                &a.desde,
                &a.hacia,
                a.curva,
                a.ganancia,
                a.desplazamiento,
            )?;
        }
        g.orden_topologico()?;
        if self.modular_luces {
            let n = g.nodo("luz_intensidad").ok_or("Falta el destino de luz")?;
            if n.minimo < 0.
                || n.maximo > 2.
                || n.dominio != douno_nucleos::grafo_creativo::Dominio::Luz
            {
                return Err("Destino de luz fuera de rango".into());
            }
        }
        g.evaluar(&[])?;
        Ok(g)
    }
    pub fn editar(&self) -> Result<Edit> {
        self.reconstruir()?;
        let registro = Registro::nuevo(
            "grafo-creativo-v1".into(),
            "grafo_creativo".into(),
            None,
            None,
            serde_json::to_value(self)?,
            vec![format!(
                "{} señales y {} conexiones de secuencia",
                self.nodos.len(),
                self.aristas.len()
            )],
        )?;
        Ok(Edit::SetPrimitive { registro })
    }
}

pub fn leer(r: &Registro) -> Result<GrafoCreativo> {
    if r.clase != "grafo_creativo" || r.id != "grafo-creativo-v1" {
        return Err("Identidad de grafo inválida".into());
    }
    serde_json::from_value::<Documento>(r.payload.clone())?.reconstruir()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{self, Action, Request};
    #[test]
    fn persistir_reabrir_deshacer_y_rehacer() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "edit-grafo-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        commands::create(&path, "test")?;
        let base = commands::view(&path)?.status.document_sha256;
        let g = grafo_canonico();
        let d = Documento::from(&g);
        let aplicar = |change: Action| -> Result<()> {
            let expected_revision = commands::view(&path)?.status.revision;
            let req = Request {
                expected_revision,
                request_id: format!("grafo-{expected_revision}"),
                change,
            };
            commands::preview(&path, &req)?;
            commands::commit(&path, req)?;
            Ok(())
        };
        aplicar(Action::Edit {
            ops: vec![d.editar()?],
        })?;
        let v = commands::view(&path)?;
        let registros = crate::primitivas::read(&v.document)?;
        assert_eq!(leer(&registros[0])?, g);
        aplicar(Action::Undo)?;
        assert_eq!(commands::view(&path)?.status.document_sha256, base);
        aplicar(Action::Redo)?;
        assert_eq!(
            commands::view(&path)?.status.document_sha256,
            v.status.document_sha256
        );
        std::fs::remove_dir_all(path)?;
        Ok(())
    }
    #[test]
    fn rechazar_ciclos_y_versiones() {
        let mut d = Documento::from(&grafo_canonico());
        d.version = 2;
        assert!(d.editar().is_err());
        d.version = 1;
        d.aristas[0].hacia = d.aristas[0].desde.clone();
        assert!(d.editar().is_err());
    }
}
