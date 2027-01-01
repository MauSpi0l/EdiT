use super::*;
use studio::conexiones::{self, Documento};

impl Workspace {
    pub(super) fn abrir_conexiones(&mut self) -> Result<()> {
        let v = self.view.as_ref().ok_or("Abre un proyecto")?;
        let filas = studio::primitivas::read(&v.document)?;
        let grafo = match filas.iter().find(|r| r.clase == "grafo_creativo") {
            Some(r) => serde_json::from_value(r.payload.clone())?,
            None => Documento::from(&conexiones::grafo_canonico()),
        };
        self.conexiones = Some((v.status.document_sha256.clone(), grafo));
        Ok(())
    }
    pub(super) fn mostrar_conexiones(&mut self, ctx: &egui::Context, busy: bool) {
        let Some((hash, doc)) = &mut self.conexiones else {
            return;
        };
        if self
            .view
            .as_ref()
            .is_none_or(|v| v.status.document_sha256 != *hash)
        {
            self.conexiones = None;
            self.status = "Cambió el proyecto. Vuelve a abrir las conexiones.".into();
            return;
        }
        let mut abierta = true;
        let mut aplicar = None;
        egui::Window::new("Grafo creativo")
            .open(&mut abierta)
            .default_width(520.)
            .show(ctx, |ui| {
                ui.label("Simula señales y guarda los enlaces del proyecto.");
                if doc.nodos.iter().any(|n| n.id == "luz_intensidad") {
                    ui.checkbox(
                        &mut doc.modular_luces,
                        "Aplicar intensidad a la luz ambiente 3D en vista previa y entrega",
                    );
                }
                ui.menu_button("Reemplazar con plantilla", |ui| components::menu_acotado(ui, |ui| {
                    for a in conexiones::catalogo_acoplamientos() {
                        if ui.button(a.nombre).on_hover_text(a.descripcion).clicked() {
                            if let Some(g) = conexiones::plantilla(a.id) {
                                *doc = Documento::from(&g);
                            }
                            ui.close_menu();
                        }
                    }
                }));
                egui::ScrollArea::vertical()
                    .max_height(330.)
                    .show(ui, |ui| {
                        for n in &mut doc.nodos {
                            ui.horizontal(|ui| {
                                ui.label(&n.nombre);
                                ui.add(
                                    egui::DragValue::new(&mut n.base)
                                        .range(n.minimo..=n.maximo)
                                        .speed(0.01)
                                        .suffix(format!(" {}", n.unidad)),
                                );
                            });
                        }
                        ui.separator();
                        for a in &mut doc.aristas {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} → {}", a.desde, a.hacia));
                                ui.add(
                                    egui::DragValue::new(&mut a.ganancia)
                                        .speed(0.01)
                                        .prefix("× "),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut a.desplazamiento)
                                        .speed(0.01)
                                        .prefix("+ "),
                                );
                            });
                        }
                        if let Ok(g) = doc.reconstruir() {
                            if let Ok(e) = g.evaluar(&[]) {
                                ui.separator();
                                for (id, valor) in e.valores {
                                    if doc.aristas.iter().any(|a| a.hacia == id) {
                                        ui.label(format!("{id} = {valor:.3}"));
                                    }
                                }
                            }
                        }
                    });
                if ui
                    .add_enabled(!busy, egui::Button::new("Guardar conexiones"))
                    .clicked()
                {
                    aplicar = Some(doc.editar());
                }
            });
        if !abierta {
            self.conexiones = None;
        }
        if let Some(result) = aplicar {
            match result {
                Ok(op) => {
                    self.conexiones = None;
                    self.edit(ctx, Action::Edit { ops: vec![op] });
                }
                Err(e) => self.status = e.to_string(),
            }
        }
    }
}
