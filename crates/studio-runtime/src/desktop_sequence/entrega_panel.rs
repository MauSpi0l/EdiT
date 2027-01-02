//! Inspector del espacio Exportación: presets, entrega y control
//! de calidad (QC) de lo que va a salir — nunca los ajustes del
//! clip (Transformar y compañía viven en Edición). Comparte la
//! misma elección de entrega que el panel de Salida de la
//! izquierda: elegir preset aquí o allí es la misma elección, y
//! la acción de entregar sigue estando en Salida.
use super::*;
use studio::entrega_gui::SubtitulosEntrega;

impl Workspace {
    pub(super) fn inspector_entrega(&mut self, ui: &mut egui::Ui, busy: bool) {
        components::heading(ui, "Exportación");
        match &self.view {
            Some(v) => {
                let p = &v.document.sequence.profile;
                let fps = p.fps.num as f64 / p.fps.den.max(1) as f64;
                let segundos = v.document.sequence.frames as f64 / fps.max(1.0);
                ui.small(format!(
                    "{} × {} · {:.2} fps · {} cuadros · {:.1} s · Rev. {}",
                    p.width,
                    p.height,
                    fps,
                    v.document.sequence.frames,
                    segundos,
                    v.status.revision
                ));
            }
            None => {
                ui.small("Primero añade un video, una foto o una pista de audio.");
            }
        }
        if self.has_unsaved_clip() {
            ui.colored_label(
                crate::desktop_ui::tokens::ACCENT_TEXT,
                "Los ajustes sin aplicar quedan fuera de la exportación.",
            );
        }

        ui.separator();
        components::heading(ui, "Control de calidad");
        match &self.entrega_resumen {
            Some(resumen) => {
                ui.label(egui::RichText::new(&resumen.titular).strong());
                for linea in &resumen.lineas {
                    ui.small(linea);
                }
                if let Some(salida) = &resumen.salida {
                    ui.small(format!(
                        "Archivo · {}",
                        super::room::nombre_archivo_limpio(salida)
                    ));
                }
            }
            None => {
                ui.small(
                    "Todavía no hay entrega en esta sesión. Al entregar, aquí queda el QC en llano: cuadros, duración, volumen y picos del archivo producido; lo no medido se dice, no se aprueba a ciegas.",
                );
            }
        }
        ui.separator();
        components::heading(ui, "Entrega");
        let salida = self
            .entrega
            .salida_para(std::path::Path::new(&self.output));
        ui.small(format!(
            "Destino · {}",
            super::room::nombre_archivo_limpio(&salida)
        ));
        ui.small(format!(
            "Subtítulos · {}",
            match self.entrega.subtitulos {
                SubtitulosEntrega::Sin => "sin subtítulos",
                SubtitulosEntrega::Quemados => "quemados en pantalla",
                SubtitulosEntrega::EnPista => "en pista / archivos",
            }
        ));
        ui.small(format!(
            "Sonido · {}",
            if self.entrega.sonido_51 {
                "5.1"
            } else {
                "estéreo"
            }
        ));
        if self.entrega.fundido_cuadros > 0 {
            ui.small(format!(
                "Fundido entre planos · {} cuadros",
                self.entrega.fundido_cuadros
            ));
        }
        if self.deliver_pq {
            ui.small("Montaje completo · HDR PQ 10 bits / BT.2020");
        }
        if let Some(motivo) = self.entrega.abstencion_ruta_propia() {
            ui.colored_label(crate::desktop_ui::tokens::ACCENT_TEXT, motivo);
        }
        ui.small("Entrega desde el panel de Salida, a la izquierda.");

        ui.separator();
        components::heading(ui, "Preset de entrega");
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (id, nombre, descripcion) in studio::entrega_gui::presets_ventana() {
                    if ui
                        .selectable_label(self.entrega.preset == id, nombre)
                        .on_hover_text(descripcion)
                        .clicked()
                    {
                        self.entrega.preset = id.to_string();
                    }
                }
            });
        });
        if let Some((_, _, descripcion)) = studio::entrega_gui::presets_ventana()
            .into_iter()
            .find(|(id, _, _)| *id == self.entrega.preset)
        {
            ui.small(descripcion);
        }

    }
}