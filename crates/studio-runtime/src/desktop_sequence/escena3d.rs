//! Viewport/autoría visual 3D en la ventana de escritorio.
//!
//! La geometría y el pintado viven en `studio::panel3d`
//! (`pintar_viewport`, `asa_en`, `arrastre_desde_asa`): aquí solo se
//! muestra el buffer, se etiquetan las asas en lenguaje de editor y
//! se recoge el puntero. Clic elige el objeto bajo el cursor;
//! arrastrar un asa escribe la clave del cuadro actual por la misma
//! operación journalada del modelo probado (`op_gizmo`), con sus
//! motivos y deshacer exacto. Sin escena en el cuadro se dice y se
//! ofrece crearla aquí; nunca se sustituye nada en silencio.
use super::*;
use studio::panel3d::{self, ModoGizmo, PintadoViewport};

const ANCHO: usize = 480;
const ALTO: usize = 270;

struct Arrastre {
    asa: usize,
    desde: [f64; 2],
    registro: String,
    pieza: panel3d::PiezaEscena3d,
    motivo: String,
}

pub(super) struct Panel {
    pub(super) abierto: bool,
    modo: ModoGizmo,
    objeto: Option<String>,
    textura: Option<egui::TextureHandle>,
    clave: Option<(String, u64, Option<String>, ModoGizmo)>,
    pintado: Option<PintadoViewport>,
    arrastre: Option<Arrastre>,
    aviso: String,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            abierto: false,
            modo: ModoGizmo::Mover,
            objeto: None,
            textura: None,
            clave: None,
            pintado: None,
            arrastre: None,
            aviso: String::new(),
        }
    }
}

impl Panel {
    /// El espacio 3D abre el visor al entrar: la pestaña ya es el
    /// gesto; el checkbox sigue permitiendo cerrarlo.
    pub(super) fn abrir(&mut self) {
        self.abierto = true;
    }

    pub(super) fn limpiar(&mut self) {
        self.arrastre = None;
        self.clave = None;
        self.pintado = None;
    }

    /// Objeto elegido en el viewport: el inspector del dock lo
    /// sigue (selección única entre lienzo y jerarquía).
    pub(super) fn objeto_actual(&self) -> Option<&str> {
        self.objeto.as_deref()
    }

    pub(super) fn fijar_objeto(&mut self, objeto: Option<String>) {
        self.objeto = objeto;
    }

    fn ajuste(&self, shift: bool) -> Option<f64> {
        // Mayús = imán, como en el resto de gestos del editor.
        shift.then_some(match self.modo {
            ModoGizmo::Mover => 0.25,
            ModoGizmo::Rotar => 15.,
            ModoGizmo::Escalar => 0.1,
        })
    }
}

impl Workspace {
    pub(super) fn escena3d_viewport(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        action: &mut Option<Action>,
        seek: &mut bool,
        alto_max: f32,
    ) {
        // Sin cromo sobre el visor: el espacio 3D ya lo abre y la
        // jerarquía de abajo elige objetos.
        if !self.escena3d.abierto {
            ui.checkbox(&mut self.escena3d.abierto, "Escena 3D");
        }
        if !self.escena3d.abierto {
            return;
        }
        let Some(v) = &self.view else {
            ui.small("Abre un montaje.");
            return;
        };
        let (sha, revision, frames) = (
            v.status.document_sha256.clone(),
            v.status.revision,
            v.document.sequence.frames.max(0) as u64,
        );
        let registros = match studio::primitivas::read(&v.document) {
            Ok(r) => r,
            Err(e) => {
                ui.small(e.to_string());
                return;
            }
        };
        let frame = self.frame;
        let pieza = match panel3d::pieza_en_frame(&registros, frame) {
            Ok(p) => p,
            Err(e) => {
                ui.small(e.to_string());
                return;
            }
        };
        let Some((registro, pieza)) = pieza else {
            self.escena3d.pintado = None;
            self.escena3d.clave = None;
            // Lienzo vacío protagonista, no una fila de texto: el
            // hueco de la escena se ve como escena.
            let w = ui.available_width().max(80.);
            let h = (w * ALTO as f32 / ANCHO as f32).min(alto_max.clamp(120., 420.));
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, 4., Color32::from_rgb(9, 10, 13));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Sin escena 3D en este cuadro",
                egui::FontId::proportional(13.),
                Color32::from_gray(150),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !busy && frame < frames,
                        egui::Button::new("Crear escena aquí"),
                    )
                    .clicked()
                {
                    let end = (frame + 90).min(frames);
                    let id = format!("escena3d-{frame}-{revision}");
                    match panel3d::op_escena3d(&id, &panel3d::pieza_inicial(frame, end)) {
                        Ok(op) => {
                            *action = Some(Action::Edit { ops: vec![op] });
                            self.escena3d.objeto = Some("esfera".into());
                            self.escena3d.aviso = "Escena creada.".into();
                        }
                        Err(e) => self.escena3d.aviso = e.to_string(),
                    }
                }
                for r in registros
                    .iter()
                    .filter(|r| r.clase == "scene3d" && r.enabled)
                {
                    if let Ok(p) =
                        serde_json::from_value::<panel3d::PiezaEscena3d>(r.payload.clone())
                    {
                        if ui
                            .small_button(format!("Ir al cuadro {}", p.start))
                            .clicked()
                        {
                            self.frame = p.start.min(frames.saturating_sub(1));
                            *seek = true;
                        }
                    }
                }
            });
            if !self.escena3d.aviso.is_empty() {
                ui.small(&self.escena3d.aviso);
            }
            return;
        };

        // Barra mínima: solo el modo de gizmo. Los objetos se
        // eligen en el visor o en la jerarquía de abajo.
        ui.horizontal_wrapped(|ui| {
            for (modo, nombre) in [
                (ModoGizmo::Mover, "Mover"),
                (ModoGizmo::Rotar, "Rotar"),
                (ModoGizmo::Escalar, "Escalar"),
            ] {
                ui.selectable_value(&mut self.escena3d.modo, modo, nombre);
            }
        });
        if self
            .escena3d
            .objeto
            .as_ref()
            .is_some_and(|id| !pieza.escena.objetos.iter().any(|o| &o.id == id))
        {
            self.escena3d.objeto = None;
        }

        // Pintado a buffer, cacheado por documento/cuadro/elección/modo.
        let clave = (sha, frame, self.escena3d.objeto.clone(), self.escena3d.modo);
        if self.escena3d.clave.as_ref() != Some(&clave) {
            match panel3d::pintar_viewport(
                &pieza,
                frame,
                ANCHO,
                ALTO,
                self.escena3d.objeto.as_deref(),
                self.escena3d.modo,
            ) {
                Ok(pintado) => {
                    let imagen =
                        egui::ColorImage::from_rgba_unmultiplied([ANCHO, ALTO], &pintado.rgba);
                    if let Some(t) = &mut self.escena3d.textura {
                        t.set(imagen, egui::TextureOptions::LINEAR);
                    } else {
                        self.escena3d.textura = Some(ui.ctx().load_texture(
                            "escena3d-viewport",
                            imagen,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                    self.escena3d.pintado = Some(pintado);
                    self.escena3d.clave = Some(clave);
                }
                Err(e) => {
                    self.escena3d.aviso = e.to_string();
                    self.escena3d.pintado = None;
                    self.escena3d.clave = Some(clave);
                }
            }
        }
        let Some(pintado) = self.escena3d.pintado.clone() else {
            if !self.escena3d.aviso.is_empty() {
                ui.small(&self.escena3d.aviso);
            }
            return;
        };

        let w = ui.available_width().max(80.);
        // El viewport llena el lienzo del dock sin abarcar la
        // pantalla: alto acotado por quien reparte el espacio.
        let h = (w * ALTO as f32 / ANCHO as f32).min(alto_max.clamp(120., 420.));
        let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), egui::Sense::hover());
        let escala = (rect.width() / ANCHO as f32).min(rect.height() / ALTO as f32);
        let dst = Rect::from_center_size(
            rect.center(),
            Vec2::new(ANCHO as f32 * escala, ALTO as f32 * escala),
        );
        ui.painter()
            .rect_filled(dst, 4., Color32::from_rgb(9, 10, 13));
        if let Some(t) = &self.escena3d.textura {
            ui.painter().image(
                t.id(),
                dst,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let a_pantalla = |p: [f64; 2]| {
            egui::pos2(
                dst.left() + p[0] as f32 * escala,
                dst.top() + p[1] as f32 * escala,
            )
        };
        // Etiquetas de las asas y nombre del objeto elegido.
        for asa in &pintado.asas {
            let pos = match asa.forma {
                panel3d::FormaAsa::Anillo => {
                    a_pantalla([asa.hasta[0], asa.desde[1] - (asa.hasta[0] - asa.desde[0])])
                }
                _ => a_pantalla(asa.hasta) + Vec2::new(8., -6.),
            };
            ui.painter().text(
                pos,
                egui::Align2::LEFT_CENTER,
                asa.etiqueta,
                egui::FontId::proportional(12.),
                Color32::from_rgb(asa.color[0], asa.color[1], asa.color[2]),
            );
        }
        if let (Some(centro), Some(id)) = (pintado.centro, &pintado.seleccionado) {
            let nombre = pintado
                .objetos
                .iter()
                .find(|(o, _)| o == id)
                .map(|(_, n)| n.as_str())
                .unwrap_or(id);
            ui.painter().text(
                a_pantalla(centro) + Vec2::new(0., 26.),
                egui::Align2::CENTER_CENTER,
                nombre,
                egui::FontId::proportional(12.),
                IRIS,
            );
        }
        if !pintado.ejes_ocultos.is_empty() && pintado.seleccionado.is_some() {
            ui.small(format!(
                "Eje {} hacia la cámara: usa otro eje.",
                pintado.ejes_ocultos.join(", ")
            ));
        }

        // Puntero: clic elige, arrastre de asa escribe la clave.
        let respuesta = ui.interact(
            dst,
            ui.id().with("escena3d-viewport"),
            egui::Sense::click_and_drag(),
        );
        let a_px = |p: Pos2| {
            [
                f64::from((p.x - dst.left()) / escala),
                f64::from((p.y - dst.top()) / escala),
            ]
        };
        if !busy && respuesta.drag_started() {
            if let Some(origen) = ui.ctx().input(|i| i.pointer.press_origin()) {
                let desde = a_px(origen);
                let tolerancia = f64::from(10. / escala.max(0.01));
                if let Some(asa) = panel3d::asa_en(&pintado, desde, tolerancia) {
                    self.escena3d.arrastre = Some(Arrastre {
                        asa,
                        desde,
                        registro: registro.clone(),
                        pieza: pieza.clone(),
                        motivo: String::new(),
                    });
                }
            }
        }
        if self.escena3d.arrastre.is_some() {
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                self.escena3d.arrastre = None;
                self.escena3d.aviso = "Arrastre cancelado.".into();
            } else if let Some(puntero) = respuesta.interact_pointer_pos() {
                let hasta = a_px(puntero);
                let (asa, desde, registro_a, pieza_a) = {
                    let a = self.escena3d.arrastre.as_ref().unwrap();
                    (a.asa, a.desde, a.registro.clone(), a.pieza.clone())
                };
                ui.painter()
                    .line_segment([a_pantalla(desde), puntero], Stroke::new(1., IRIS));
                let shift = ui.ctx().input(|i| i.modifiers.shift);
                let ajuste = self.escena3d.ajuste(shift);
                let arrastre = panel3d::arrastre_desde_asa(
                    &pintado,
                    asa,
                    self.escena3d.modo,
                    frame,
                    desde,
                    hasta,
                    ajuste,
                );
                let motivo = arrastre
                    .as_ref()
                    .map_err(|e| e.to_string())
                    .and_then(|a| {
                        panel3d::aplicar_gizmo(&pieza_a, a)
                            .map(|r| r.motivos.join(" · "))
                            .map_err(|e| e.to_string())
                    })
                    .unwrap_or_else(|e| e);
                if let Some(a) = &mut self.escena3d.arrastre {
                    a.motivo = motivo.clone();
                }
                if respuesta.drag_stopped() {
                    self.escena3d.arrastre = None;
                    let lejos = (hasta[0] - desde[0]).hypot(hasta[1] - desde[1]);
                    if lejos > 2. {
                        match arrastre.and_then(|a| panel3d::op_gizmo(&registro_a, &pieza_a, &a)) {
                            Ok(op) => {
                                *action = Some(Action::Edit { ops: vec![op] });
                                self.escena3d.aviso = motivo;
                            }
                            Err(e) => self.escena3d.aviso = e.to_string(),
                        }
                    }
                }
            }
        }
        if !busy && respuesta.clicked() && self.escena3d.arrastre.is_none() {
            if let Some(p) = respuesta.interact_pointer_pos() {
                let px = a_px(p);
                let (x, y) = (
                    px[0].floor().clamp(0., (ANCHO - 1) as f64) as usize,
                    px[1].floor().clamp(0., (ALTO - 1) as f64) as usize,
                );
                match panel3d::viewport_seleccionar(&pieza, frame, ANCHO, ALTO, x, y) {
                    Ok(Some(sel)) => {
                        self.escena3d.aviso = format!("«{}» elegido.", sel.objeto);
                        self.escena3d.objeto = Some(sel.objeto);
                    }
                    Ok(None) => {
                        self.escena3d.objeto = None;
                        self.escena3d.aviso =
                            "Sin objeto ahí."
                                .into();
                    }
                    Err(e) => self.escena3d.aviso = e.to_string(),
                }
            }
        }
        let motivo = self
            .escena3d
            .arrastre
            .as_ref()
            .map(|a| a.motivo.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| self.escena3d.aviso.clone());
        if !motivo.is_empty() {
            ui.small(RichText::new(motivo).color(IRIS));
        }
    }
}
