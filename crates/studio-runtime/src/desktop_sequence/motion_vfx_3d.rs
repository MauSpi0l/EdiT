//! Espacios Motion / VFX nodal / 3D / IA del rubro Gráficos.
//!
//! Pinta sobre el modelo probado `studio::superficie_motion_vfx_3d`:
//! cada botón devuelve la operación existente del journal (mismo
//! documento, selección, cursor y undo que el resto del editor).
//! El inspector muestra solo el nodo/objeto activo; la IA no tiene
//! ventana fingida: se pinta el estado MCP real y sus snippets.
use super::*;
use douno_linear_render::scene3d::{ClaveObjeto, Geometria, Interpolacion, Material, Transform};
use studio::superficie_motion_vfx_3d as ws;
use studio::timeline_effects::Param;

#[derive(Clone)]
struct Borrador3d {
    clave: (String, String, String),
    transform: Transform,
    material: Material,
    geometria: Option<Geometria>,
}

#[derive(Clone)]
pub(super) struct Panel {
    dominio: ws::DominioWs,
    nodo_activo: Option<String>,
    param_activo: Param,
    expr_param: String,
    expr_texto: String,
    plantilla_nombre: String,
    aviso: String,
    contador: u64,
    autonomo_snippet: bool,
    objeto3d: Option<String>,
    borrador3d: Option<Borrador3d>,
    luz_activa: Option<String>,
    borrador_luz: Option<(String, f32, [f32; 3])>,
    borrador_splats: Option<(String, i32, i32, u32, u32)>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            dominio: ws::DominioWs::Motion,
            nodo_activo: None,
            param_activo: Param::X,
            expr_param: "opacity".into(),
            expr_texto: "0.5 + 0.5*sin(pi*t)".into(),
            plantilla_nombre: "Mi plantilla".into(),
            aviso: String::new(),
            contador: 0,
            autonomo_snippet: false,
            objeto3d: None,
            borrador3d: None,
            luz_activa: None,
            borrador_luz: None,
            borrador_splats: None,
        }
    }
}

impl Panel {
    pub(super) fn fijar_dominio(&mut self, dominio: ws::DominioWs) { self.dominio = dominio; }
    fn id(&mut self, prefijo: &str, revision: u64) -> String {
        self.contador += 1;
        format!("{prefijo}:{revision}:{}", self.contador)
    }
}

struct Contexto {
    registros: Vec<studio::primitivas::Registro>,
    frames: u64,
    revision: u64,
    sha: String,
    clip: Option<(String, u64, u64, bool, Option<String>)>,
    graficos: Vec<(String, u64, u64, bool)>,
}

impl Workspace {
    fn contexto_ws(&self) -> Contexto {
        let Some(v) = &self.view else {
            return Contexto {
                registros: vec![],
                frames: 0,
                revision: 0,
                sha: String::new(),
                clip: None,
                graficos: vec![],
            };
        };
        let buscar = |id: &str| {
            v.document
                .sequence
                .tracks
                .iter()
                .find_map(|t| t.items.iter().find(|i| i.id == id).map(|i| (t, i)))
        };
        let clip = self.selection.as_deref().and_then(buscar).map(|(_, i)| {
            (
                i.id.clone(),
                i.timeline.start.ticks.max(0) as u64,
                i.timeline.end_exclusive.ticks.max(0) as u64,
                i.locked,
                match &i.source {
                    Source::Media(sha) => Some(sha.clone()),
                    _ => None,
                },
            )
        });
        Contexto {
            registros: studio::primitivas::read(&v.document).unwrap_or_default(),
            frames: v.document.sequence.frames.max(0) as u64,
            revision: v.status.revision,
            sha: v.status.document_sha256.clone(),
            clip,
            graficos: v
                .document
                .sequence
                .tracks
                .iter()
                .filter(|t| t.role == Role::Graphics)
                .flat_map(|t| &t.items)
                .map(|i| {
                    (
                        i.id.clone(),
                        i.timeline.start.ticks.max(0) as u64,
                        i.timeline.end_exclusive.ticks.max(0) as u64,
                        i.locked,
                    )
                })
                .collect(),
        }
    }

    pub(super) fn ws_motion_vfx_3d(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        action: &mut Option<Action>,
        seek: &mut bool,
    ) {
        let mut estado = self.ws_mv3d.clone();
        ui.horizontal_wrapped(|ui| {
            for dominio in ws::DominioWs::TODOS {
                ui.selectable_value(&mut estado.dominio, dominio, dominio.etiqueta());
            }
        });
        let ctx = self.contexto_ws();
        // Una idea dominante por espacio: el grafo VFX y el visor
        // 3D mandan en alto; Motion, capas+curvas; IA, compacto.
        let alto = match estado.dominio {
            ws::DominioWs::Vfx | ws::DominioWs::TresD => 470.,
            ws::DominioWs::Motion => 400.,
            ws::DominioWs::Ia => 300.,
        };
        egui::ScrollArea::vertical()
            .id_salt("ws-motion-vfx-3d")
            .max_height(alto)
            .show(ui, |ui| {
                ui.add_enabled_ui(!busy, |ui| match estado.dominio {
                    ws::DominioWs::Motion => self.ws_motion(ui, &mut estado, &ctx, action, seek),
                    ws::DominioWs::Vfx => self.ws_vfx(ui, &mut estado, &ctx, action),
                    ws::DominioWs::TresD => self.ws_3d(ui, &mut estado, &ctx, busy, action, seek),
                    ws::DominioWs::Ia => self.ws_ia(ui, &mut estado, &ctx),
                });
                if !estado.aviso.is_empty() {
                    ui.small(RichText::new(&estado.aviso).color(IRIS));
                }
            });
        self.ws_mv3d = estado;
    }

    fn aplicar(
        estado: &mut Panel,
        action: &mut Option<Action>,
        resultado: Result<Edit>,
        aviso: &str,
    ) {
        match resultado {
            Ok(op) => {
                *action = Some(Action::Edit { ops: vec![op] });
                estado.aviso = aviso.into();
            }
            Err(e) => estado.aviso = e.to_string(),
        }
    }

    // ---------------------------------------------------------- Motion
    fn ws_motion(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        action: &mut Option<Action>,
        seek: &mut bool,
    ) {
        ui.strong("Capas");
        if ctx.graficos.is_empty() && ws::capas_motion(&ctx.registros).is_empty() {
            ui.small("Sin capas en el cursor.");
        }
        ui.horizontal_wrapped(|ui| {
            for (id, start, end, locked) in &ctx.graficos {
                let elegido = self.aux_selection.as_deref() == Some(id.as_str());
                if ui
                    .selectable_label(
                        elegido,
                        format!(
                            "{id} · {start}–{end}{}",
                            if *locked { " · bloqueada" } else { "" }
                        ),
                    )
                    .clicked()
                {
                    self.select_aux(id.clone());
                }
            }
        });
        for capa in ws::capas_motion(&ctx.registros) {
            ui.horizontal_wrapped(|ui| {
                let elegido = estado.nodo_activo.as_deref() == Some(capa.id.as_str());
                if ui
                    .selectable_label(
                        elegido,
                        format!(
                            "{} · {}",
                            ws::nombre_clase(&capa.clase),
                            if capa.enabled { "activa" } else { "en bypass" }
                        ),
                    )
                    .clicked()
                {
                    estado.nodo_activo = Some(capa.id.clone());
                }
                if elegido {
                    ui.small(&capa.detalle);
                }
                if elegido
                    && ui
                        .small_button(if capa.enabled {
                            "Desactivar"
                        } else {
                            "Activar"
                        })
                        .clicked()
                {
                    *action = Some(Action::Edit {
                        ops: vec![Edit::SetPrimitiveEnabled {
                            id: capa.id.clone(),
                            enabled: !capa.enabled,
                        }],
                    });
                }
            });
        }

        ui.strong("Propiedades ◆");
        let Some((clip_id, start, end, locked, fuente)) = &ctx.clip else {
            ui.small("Elige un clip para animarlo.");
            self.ws_motion_expresion_plantilla(ui, estado, ctx, action, None);
            return;
        };
        let n = end.saturating_sub(*start);
        let at = self.frame.checked_sub(*start).filter(|f| *f < n);
        for propiedad in ws::propiedades_motion(&self.motion, at, n) {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(
                        estado.param_activo == propiedad.param,
                        format!(
                            "{} · {:.3}{}",
                            propiedad.etiqueta,
                            propiedad.valor_en_cursor,
                            if propiedad.diamante_en_cursor {
                                " ◆"
                            } else {
                                ""
                            }
                        ),
                    )
                    .clicked()
                {
                    estado.param_activo = propiedad.param;
                }
                for clave in &propiedad.claves {
                    if ui
                        .small_button(format!("◆{}", clave.frame_local))
                        .on_hover_text(format!("valor {:.3} · ir al cuadro", clave.valor))
                        .clicked()
                    {
                        self.frame = start + clave.frame_local;
                        *seek = true;
                    }
                }
                if propiedad.claves.is_empty() {
                    ui.small("sin ◆");
                }
            });
        }
        // Curvas de valor y velocidad + Bézier de la clave en el
        // cursor (o de la primera clave del parámetro activo).
        let param = estado.param_activo;
        let clave_cursor = at.and_then(|at| {
            self.motion.channels.get_mut(&param).and_then(|c| {
                c.points
                    .iter_mut()
                    .find(|k| (if k.end { n.saturating_sub(1) } else { k.frame }) == at)
            })
        });
        match clave_cursor {
            Some(clave) => {
                motion::easing(ui, &mut clave.ease);
            }
            None => {
                let ease = self
                    .motion
                    .channels
                    .get(&param)
                    .and_then(|c| c.points.first())
                    .map(|k| k.ease)
                    .unwrap_or(studio::timeline_effects::Interpolation::Linear);
                motion::graph(ui, ease);
                ui.small("Cursor sobre un ◆: Bézier.");
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !locked && fuente.is_some(),
                    egui::Button::new("Aplicar al clip"),
                )
                .clicked()
            {
                *action = Some(Action::Edit {
                    ops: vec![Edit::SetMotion {
                        id: clip_id.clone(),
                        source_sha256: fuente.clone().unwrap_or_default(),
                        motion: self.motion.clone(),
                    }],
                });
                estado.aviso = "Motion aplicado.".into();
            }
        });
        self.ws_motion_expresion_plantilla(ui, estado, ctx, action, Some((*start, n)));
    }

    fn ws_motion_expresion_plantilla(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        action: &mut Option<Action>,
        clip: Option<(u64, u64)>,
    ) {
        ui.collapsing("Expresión y plantilla", |ui| {
        ui.strong("Expresión");
        ui.horizontal_wrapped(|ui| {
            for (valor, nombre) in [
                ("opacity", "Opacidad"),
                ("x", "Horizontal"),
                ("y", "Vertical"),
                ("width", "Ancho"),
                ("height", "Alto"),
                ("rotation", "Rotación"),
            ] {
                ui.selectable_value(&mut estado.expr_param, valor.to_string(), nombre);
            }
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut estado.expr_texto)
                    .hint_text("0.5 + 0.5*sin(pi*t) · wiggle, frame, tau, dur, pi"),
            );
            if ui.button("Aplicar").clicked() {
                let start = self.frame.min(ctx.frames.saturating_sub(1));
                let end = (start + 90).min(ctx.frames.max(start + 1));
                let id = estado.id("expression", ctx.revision);
                let resultado = ws::op_expresion_rapida(
                    &id,
                    start,
                    end,
                    &estado.expr_param,
                    &estado.expr_texto,
                );
                Self::aplicar(
                    estado,
                    action,
                    resultado,
                    "Expresión aplicada.",
                );
            }
        });
        ui.strong("Plantilla compartible");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut estado.plantilla_nombre);
            let habilitado = clip.is_some_and(|(_, n)| (1..=3600).contains(&n));
            if ui
                .add_enabled(
                    habilitado,
                    egui::Button::new("Guardar plantilla"),
                )
                .on_hover_text("Los canales con ◆ viajan animados con su Bézier; digest firmado")
                .clicked()
            {
                let (start, n) = clip.unwrap_or((self.frame, 90));
                let id = estado.id("motion_template", ctx.revision);
                let resultado = ws::op_plantilla_desde_motion(
                    &id,
                    &estado.plantilla_nombre,
                    &self.motion,
                    start,
                    n,
                );
                Self::aplicar(
                    estado,
                    action,
                    resultado,
                    "Plantilla guardada.",
                );
            }
        });
        });
    }

    // ------------------------------------------------------------- VFX
    fn ws_vfx(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        action: &mut Option<Action>,
    ) {
        let nodos = ws::nodos(&ctx.registros);
        if nodos.is_empty() {
            ui.small("Sin nodos VFX. Aplica efectos desde el panel izquierdo.");
        } else {
            // Lienzo nodal: columnas por grupo, líneas en orden de pila.
            let grupos: Vec<ws::GrupoVfx> = ws::GrupoVfx::TODOS
                .into_iter()
                .filter(|g| nodos.iter().any(|n| n.grupo == *g))
                .collect();
            let filas = grupos
                .iter()
                .map(|g| nodos.iter().filter(|n| n.grupo == *g).count())
                .max()
                .unwrap_or(1);
            let ancho = ui.available_width().max(120.);
            let alto = 30. + filas as f32 * 48.;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ancho, alto), egui::Sense::hover());
            let col = ancho / grupos.len() as f32;
            let centro = |nodo: &ws::NodoVfx| {
                let c = grupos.iter().position(|g| *g == nodo.grupo).unwrap_or(0);
                let f = nodos
                    .iter()
                    .filter(|n| n.grupo == nodo.grupo)
                    .position(|n| n.id == nodo.id)
                    .unwrap_or(0);
                egui::pos2(
                    rect.left() + col * c as f32 + col / 2.,
                    rect.top() + 38. + f as f32 * 48.,
                )
            };
            for (i, grupo) in grupos.iter().enumerate() {
                ui.painter().text(
                    egui::pos2(rect.left() + col * i as f32 + col / 2., rect.top() + 10.),
                    egui::Align2::CENTER_CENTER,
                    grupo.etiqueta(),
                    egui::FontId::proportional(10.),
                    Color32::from_gray(140),
                );
            }
            for par in nodos.windows(2) {
                ui.painter().line_segment(
                    [centro(&par[0]), centro(&par[1])],
                    Stroke::new(
                        1.5,
                        if par[0].enabled && par[1].enabled {
                            IRIS
                        } else {
                            Color32::from_rgb(90, 90, 105)
                        },
                    ),
                );
            }
            for nodo in &nodos {
                let c = centro(nodo);
                let caja = Rect::from_center_size(c, Vec2::new((col - 10.).max(40.), 38.));
                let activo = estado.nodo_activo.as_deref() == Some(nodo.id.as_str());
                if ui
                    .interact(
                        caja,
                        ui.id().with(("nodo-vfx", &nodo.id)),
                        egui::Sense::click(),
                    )
                    .clicked()
                {
                    estado.nodo_activo = Some(nodo.id.clone());
                }
                ui.painter().rect_filled(
                    caja,
                    5.,
                    if activo {
                        Color32::from_rgb(88, 78, 140)
                    } else if nodo.enabled {
                        Color32::from_rgb(42, 45, 55)
                    } else {
                        Color32::from_rgb(28, 29, 34)
                    },
                );
                ui.painter().text(
                    c,
                    egui::Align2::CENTER_CENTER,
                    format!(
                        "{}{}",
                        ws::nombre_clase(&nodo.clase),
                        if nodo.enabled { "" } else { " · bypass" }
                    ),
                    egui::FontId::proportional(11.),
                    Color32::WHITE,
                );
            }
        }

        // Inspector: solo el nodo activo.
        let activo = estado
            .nodo_activo
            .as_deref()
            .and_then(|id| nodos.iter().find(|n| n.id == id).cloned());
        match activo {
            None => {}
            Some(nodo) => {
                ui.strong(format!(
                    "{} · {}",
                    ws::nombre_clase(&nodo.clase),
                    nodo.grupo.etiqueta()
                ));
                if self.espacio == douno_session::busqueda::Espacio::Douno {
                    ui.small(format!(
                        "clase {} · id {} · pila {}",
                        nodo.clase, nodo.id, nodo.posicion
                    ));
                }
                if let Some(item) = &nodo.item {
                    ui.small(format!("sobre el clip {item}"));
                }
                for motivo in &nodo.motivos {
                    ui.small(motivo);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if nodo.enabled {
                            "Desactivar"
                        } else {
                            "Activar"
                        })
                        .clicked()
                    {
                        *action = Some(Action::Edit {
                            ops: vec![ws::op_alternar(&nodo)],
                        });
                    }
                    if ui
                        .button("Solo")
                        .on_hover_text(
                            "Deja solo este nodo activo en este alcance; journalado y deshacible",
                        )
                        .clicked()
                    {
                        let ops = ws::ops_solo(&ctx.registros, &nodo.id);
                        if ops.is_empty() {
                            estado.aviso = "Ya es el único nodo activo.".into();
                        } else {
                            *action = Some(Action::Edit { ops });
                            estado.aviso = "Solo activo; «Restaurar todo» reactiva.".into();
                        }
                    }
                    ui.menu_button("···", |ui| {
                        if ui
                            .add_enabled(
                                ws::op_mover(&ctx.registros, &nodo.id, -1).is_some(),
                                egui::Button::new("Subir en la pila"),
                            )
                            .clicked()
                        {
                            if let Some(op) = ws::op_mover(&ctx.registros, &nodo.id, -1) {
                                *action = Some(Action::Edit { ops: vec![op] });
                            }
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                ws::op_mover(&ctx.registros, &nodo.id, 1).is_some(),
                                egui::Button::new("Bajar en la pila"),
                            )
                            .clicked()
                        {
                            if let Some(op) = ws::op_mover(&ctx.registros, &nodo.id, 1) {
                                *action = Some(Action::Edit { ops: vec![op] });
                            }
                            ui.close_menu();
                        }
                        if ui.button("Duplicar").clicked() {
                            let nuevo = estado.id("copia", ctx.revision);
                            *action = Some(Action::Edit {
                                ops: vec![Edit::DuplicatePrimitive {
                                    id: nodo.id.clone(),
                                    new_id: nuevo,
                                }],
                            });
                            ui.close_menu();
                        }
                        if ui
                            .button("Quitar")
                            .on_hover_text("Deshacer lo restaura exacto")
                            .clicked()
                        {
                            *action = Some(Action::Edit {
                                ops: vec![Edit::RemovePrimitive {
                                    id: nodo.id.clone(),
                                }],
                            });
                            estado.nodo_activo = None;
                            ui.close_menu();
                        }
                    });
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Restaurar todo").clicked() {
                let ops = ws::ops_restaurar(&ctx.registros);
                if ops.is_empty() {
                    estado.aviso = "Ningún nodo en bypass.".into();
                } else {
                    *action = Some(Action::Edit { ops });
                }
            }
            ui.menu_button("Grafo", |ui| {
                if ui
                    .button("Conectar dominios")
                    .on_hover_text("Grafo canónico modulando la luz 3D en preview y entrega")
                    .clicked()
                {
                    let resultado = ws::op_conectar_dominios(&ctx.registros);
                    Self::aplicar(
                        estado,
                        action,
                        resultado,
                        "Dominios conectados.",
                    );
                    ui.close_menu();
                }
                if ui.button("Abrir conexiones").clicked() {
                    if let Err(e) = self.abrir_conexiones() {
                        estado.aviso = e.to_string();
                    }
                    ui.close_menu();
                }
                if ui.button("Plugin WASM").clicked() {
                    self.controles.abrir_efectos();
                    ui.close_menu();
                }
            });
        });
        let enlaces = ws::enlaces_existentes(&ctx.registros);
        if !enlaces.is_empty() {
            ui.collapsing(format!("Conexiones · {}", enlaces.len()), |ui| {
                for enlace in enlaces {
                    ui.small(enlace);
                }
            });
        }
    }

    // -------------------------------------------------------------- 3D
    fn ws_3d(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        busy: bool,
        action: &mut Option<Action>,
        seek: &mut bool,
    ) {
        // Visor con gizmo existente (selección por píxel y asas).
        self.escena3d.abrir();
        self.escena3d_viewport(ui, busy, action, seek);
        let pieza = studio::panel3d::pieza_en_frame(&ctx.registros, self.frame)
            .ok()
            .flatten();
        match pieza {
            None => {
                ui.small("Sin escena 3D en el cursor.");
            }
            Some((registro, pieza)) => {
                ui.strong("Jerarquía");
                for fila in ws::jerarquia(&pieza.escena) {
                    ui.horizontal_wrapped(|ui| {
                        ui.add_space(fila.profundidad as f32 * 16.);
                        let elegido = estado.objeto3d.as_deref() == Some(fila.id.as_str());
                        if ui
                            .selectable_label(
                                elegido,
                                format!(
                                    "{}{}{}",
                                    fila.nombre,
                                    if fila.visible { "" } else { " · oculto" },
                                    if fila.claves > 0 {
                                        format!(" ◆{}", fila.claves)
                                    } else {
                                        String::new()
                                    }
                                ),
                            )
                            .clicked()
                        {
                            estado.objeto3d = Some(fila.id.clone());
                            estado.borrador3d = None;
                        }
                        if ui
                            .small_button(if fila.visible { "Ocultar" } else { "Mostrar" })
                            .clicked()
                        {
                            let resultado =
                                ws::op_visible_objeto(&registro, &pieza, &fila.id, !fila.visible);
                            Self::aplicar(estado, action, resultado, "Visibilidad journalada.");
                        }
                    });
                }
                self.ws_3d_inspector(ui, estado, ctx, &registro, &pieza, action, seek);
                self.ws_3d_luces(ui, estado, &registro, &pieza, action);
            }
        }
        self.ws_3d_splats(ui, estado, ctx, action);
    }

    fn ws_3d_inspector(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        registro: &str,
        pieza: &studio::panel3d::PiezaEscena3d,
        action: &mut Option<Action>,
        seek: &mut bool,
    ) {
        let Some(objeto_id) = estado.objeto3d.clone() else {
            ui.small("Elige un objeto.");
            return;
        };
        let Some(objeto) = pieza.escena.objetos.iter().find(|o| o.id == objeto_id) else {
            estado.objeto3d = None;
            return;
        };
        let clave = (registro.to_string(), objeto_id.clone(), ctx.sha.clone());
        if estado.borrador3d.as_ref().is_none_or(|b| b.clave != clave) {
            estado.borrador3d = Some(Borrador3d {
                clave,
                transform: objeto.transform,
                material: objeto.material.clone(),
                geometria: objeto.geometria.clone(),
            });
        }
        ui.strong(format!(
            "{}",
            if objeto.nombre.is_empty() {
                &objeto.id
            } else {
                &objeto.nombre
            }
        ));
        // Padre en la jerarquía: menú, no fila de etiquetas.
        let padre_nombre = objeto
            .padre
            .as_deref()
            .and_then(|id| pieza.escena.objetos.iter().find(|o| o.id == id))
            .map(|o| {
                if o.nombre.is_empty() {
                    o.id.clone()
                } else {
                    o.nombre.clone()
                }
            })
            .unwrap_or_else(|| "Raíz".into());
        ui.menu_button(format!("Padre: {padre_nombre}"), |ui| {
            if ui
                .selectable_label(objeto.padre.is_none(), "Raíz")
                .clicked()
                && objeto.padre.is_some()
            {
                let resultado = ws::op_padre_objeto(registro, pieza, &objeto_id, None);
                Self::aplicar(estado, action, resultado, "Objeto en la raíz.");
                ui.close_menu();
            }
            for otro in pieza.escena.objetos.iter().filter(|o| o.id != objeto_id) {
                if ui
                    .selectable_label(
                        objeto.padre.as_deref() == Some(otro.id.as_str()),
                        if otro.nombre.is_empty() {
                            &otro.id
                        } else {
                            &otro.nombre
                        },
                    )
                    .clicked()
                {
                    let resultado =
                        ws::op_padre_objeto(registro, pieza, &objeto_id, Some(otro.id.clone()));
                    Self::aplicar(estado, action, resultado, "Jerarquía actualizada.");
                    ui.close_menu();
                }
            }
        });
        let borrador = estado.borrador3d.as_mut().unwrap();
        ui.small("Transformación");
        for (i, eje) in ["X", "Y", "Z"].iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut borrador.transform.pos[i])
                        .speed(0.05)
                        .prefix(format!("Pos {eje} ")),
                );
                ui.add(
                    egui::DragValue::new(&mut borrador.transform.rot_deg[i])
                        .speed(1.)
                        .suffix("°")
                        .prefix(format!("Rot {eje} ")),
                );
                ui.add(
                    egui::DragValue::new(&mut borrador.transform.scale[i])
                        .speed(0.05)
                        .range(0.01..=100.)
                        .prefix(format!("Esc {eje} ")),
                );
            });
        }
        ui.horizontal(|ui| {
            ui.small("Geometría");
            let actual = borrador
                .geometria
                .as_ref()
                .map(|g| g.nombre())
                .unwrap_or("vacio");
            egui::ComboBox::from_id_salt("geometria-3d")
                .selected_text(match actual {
                    "cubo" => "Cubo",
                    "esfera" => "Esfera",
                    "cilindro" => "Cilindro",
                    "cono" => "Cono",
                    "toro" => "Toro",
                    "plano" => "Plano",
                    "malla_obj" => "Malla importada",
                    _ => "Vacío/grupo",
                })
                .show_ui(ui, |ui| {
                    for (nombre, geometria) in [
                        (
                            "Cubo",
                            Some(Geometria::Cubo {
                                tamano: [1.; 3],
                                subdiv: 1,
                            }),
                        ),
                        (
                            "Esfera",
                            Some(Geometria::Esfera {
                                radio: 0.8,
                                segmentos: 32,
                                anillos: 24,
                            }),
                        ),
                        (
                            "Cilindro",
                            Some(Geometria::Cilindro {
                                radio: 0.6,
                                alto: 1.2,
                                segmentos: 32,
                                tapas: true,
                            }),
                        ),
                        (
                            "Cono",
                            Some(Geometria::Cono {
                                radio: 0.7,
                                alto: 1.2,
                                segmentos: 32,
                                tapa: true,
                            }),
                        ),
                        (
                            "Toro",
                            Some(Geometria::Toro {
                                mayor: 0.8,
                                menor: 0.3,
                                segmentos: 32,
                                anillos: 16,
                            }),
                        ),
                        (
                            "Plano",
                            Some(Geometria::Plano {
                                tamano: [4., 4.],
                                subdiv: 1,
                            }),
                        ),
                        ("Vacío/grupo", None),
                    ] {
                        let clave_geo =
                            geometria.as_ref().map(|g| g.nombre()).unwrap_or("vacio");
                        if ui.selectable_label(actual == clave_geo, nombre).clicked() {
                            borrador.geometria = geometria;
                        }
                    }
                });
        });
        ui.small("Material");
        ui.horizontal_wrapped(|ui| {
            ui.label("Color base");
            ui.color_edit_button_rgb(&mut borrador.material.base);
            ui.label("Emisivo");
            ui.color_edit_button_rgb(&mut borrador.material.emisivo);
            ui.checkbox(&mut borrador.material.doble_cara, "Doble cara");
        });
        ui.add(egui::Slider::new(&mut borrador.material.metalness, 0.0..=1.0).text("Metal"));
        ui.add(egui::Slider::new(&mut borrador.material.roughness, 0.0..=1.0).text("Rugosidad"));
        ui.add(egui::Slider::new(&mut borrador.material.opacidad, 0.0..=1.0).text("Opacidad"));
        let (transform, material, geometria) = (
            borrador.transform,
            borrador.material.clone(),
            borrador.geometria.clone(),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.button("Aplicar objeto").clicked() {
                let resultado = ws::op_editar_objeto(
                    registro,
                    pieza,
                    &objeto_id,
                    transform,
                    material.clone(),
                    geometria.clone(),
                );
                Self::aplicar(
                    estado,
                    action,
                    resultado,
                    "Objeto aplicado.",
                );
            }
            let tau = self.frame.checked_sub(pieza.start);
            if ui
                .add_enabled(
                    tau.is_some_and(|t| t < pieza.end - pieza.start),
                    egui::Button::new("◆ Clave aquí"),
                )
                .on_hover_text("Clave de animación en el cuadro actual, Bézier suave")
                .clicked()
            {
                let clave = ClaveObjeto {
                    frame: tau.unwrap_or(0),
                    pos: transform.pos,
                    rot_deg: transform.rot_deg,
                    scale: transform.scale,
                    bezier: [0.42, 0., 0.58, 1.],
                    modo: Interpolacion::Bezier,
                };
                let resultado = ws::op_clave_objeto(registro, pieza, &objeto_id, clave);
                Self::aplicar(
                    estado,
                    action,
                    resultado,
                    "Clave ◆ en este cuadro.",
                );
            }
        });
        if !objeto.claves.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.small("Animación:");
                for clave in &objeto.claves {
                    if ui.small_button(format!("◆{}", clave.frame)).clicked() {
                        self.frame = pieza.start + clave.frame;
                        *seek = true;
                    }
                }
            });
        }
        let expresiones: Vec<_> = pieza
            .expresiones
            .iter()
            .filter(|e| e.objeto.as_deref() == Some(objeto_id.as_str()))
            .collect();
        for expresion in expresiones {
            ui.small(format!(
                "Expresión gobierna {}: {}",
                expresion.canal, expresion.expresion
            ));
        }
    }

    fn ws_3d_luces(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        registro: &str,
        pieza: &studio::panel3d::PiezaEscena3d,
        action: &mut Option<Action>,
    ) {
        if pieza.escena.luces.is_empty() {
            return;
        }
        egui::CollapsingHeader::new("Iluminación")
            .default_open(estado.luz_activa.is_some())
            .show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            for luz in &pieza.escena.luces {
                let tipo = ws::luz_actual(&pieza.escena, &luz.id)
                    .map(|(_, _, t)| t)
                    .unwrap_or("");
                if ui
                    .selectable_label(
                        estado.luz_activa.as_deref() == Some(luz.id.as_str()),
                        format!("{} · {tipo}", luz.id),
                    )
                    .clicked()
                {
                    estado.luz_activa = Some(luz.id.clone());
                    estado.borrador_luz = None;
                }
            }
        });
        let Some(luz_id) = estado.luz_activa.clone() else {
            return;
        };
        if estado
            .borrador_luz
            .as_ref()
            .is_none_or(|(id, _, _)| id != &luz_id)
        {
            if let Some((intensidad, color, _)) = ws::luz_actual(&pieza.escena, &luz_id) {
                estado.borrador_luz = Some((luz_id.clone(), intensidad, color));
            }
        }
        if let Some((_, mut intensidad, mut color)) = estado.borrador_luz.clone() {
            ui.add(egui::Slider::new(&mut intensidad, 0.0..=4.0).text("Intensidad"));
            let mut aplicar_luz = false;
            ui.horizontal(|ui| {
                ui.label("Color");
                ui.color_edit_button_rgb(&mut color);
                aplicar_luz = ui.button("Aplicar luz").clicked();
            });
            estado.borrador_luz = Some((luz_id.clone(), intensidad, color));
            if aplicar_luz {
                let resultado = ws::op_luz(registro, pieza, &luz_id, intensidad, color);
                Self::aplicar(estado, action, resultado, "Luz aplicada.");
            }
        }
            });
    }

    fn ws_3d_splats(
        &mut self,
        ui: &mut egui::Ui,
        estado: &mut Panel,
        ctx: &Contexto,
        action: &mut Option<Action>,
    ) {
        ui.collapsing("Splats", |ui| {
        let piezas: Vec<_> = ctx
            .registros
            .iter()
            .filter(|r| r.clase == "splats")
            .filter_map(|r| {
                serde_json::from_value::<studio::superficie_splats::PiezaSplats>(r.payload.clone())
                    .ok()
                    .map(|p| (r.id.clone(), r.enabled, p))
            })
            .collect();
        if piezas.is_empty() {
            ui.small("Sin splats.");
        }
        for (id, enabled, pieza) in &piezas {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "{id} · cuadros {}..{}{}",
                    pieza.start,
                    pieza.end,
                    if *enabled { "" } else { " · bypass" }
                ));
                if ui
                    .small_button(if *enabled { "Desactivar" } else { "Activar" })
                    .clicked()
                {
                    *action = Some(Action::Edit {
                        ops: vec![Edit::SetPrimitiveEnabled {
                            id: id.clone(),
                            enabled: !enabled,
                        }],
                    });
                }
            });
            if estado
                .borrador_splats
                .as_ref()
                .is_none_or(|(bid, ..)| bid != id)
            {
                estado.borrador_splats = Some((
                    id.clone(),
                    pieza.orbita_grados,
                    pieza.inclinacion_grados,
                    pieza.distancia_milli,
                    pieza.opacidad_milli,
                ));
            }
            if let Some((_, mut orbita, mut inclinacion, mut distancia, mut opacidad)) =
                estado.borrador_splats.clone()
            {
                ui.add(egui::Slider::new(&mut orbita, -60..=60).text("Órbita °"));
                ui.add(egui::Slider::new(&mut inclinacion, -45..=45).text("Inclinación °"));
                ui.add(egui::Slider::new(&mut distancia, 1200..=4000).text("Distancia de cámara"));
                ui.add(egui::Slider::new(&mut opacidad, 0..=1000).text("Opacidad"));
                let aplicar_splats = ui.button("Aplicar splats").clicked();
                estado.borrador_splats =
                    Some((id.clone(), orbita, inclinacion, distancia, opacidad));
                if aplicar_splats {
                    let resultado =
                        ws::op_splats_ajuste(id, pieza, orbita, inclinacion, distancia, opacidad);
                    Self::aplicar(estado, action, resultado, "Splats journalados.");
                }
            }
        }
        if ui.small_button("Crear desde foto").clicked() {
            self.controles.abrir_relieve();
        }
        });
    }

    // -------------------------------------------------------------- IA
    fn ws_ia(&mut self, ui: &mut egui::Ui, estado: &mut Panel, ctx: &Contexto) {
        for dominio in ws::DominioWs::TODOS {
            let contrato = ws::contrato_ia(dominio);
            ui.horizontal_wrapped(|ui| {
                ui.strong(dominio.etiqueta());
                ui.small(format!(
                    "{} — vía {}",
                    contrato.que_controla,
                    contrato.herramientas.join(" · ")
                ));
            });
        }
        let journal = self
            .opened
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned());
        match &journal {
            Some(j) => ui.small(format!("{j} · rev {}", ctx.revision)),
            None => ui.small("Sin proyecto abierto."),
        };
        ui.checkbox(&mut estado.autonomo_snippet, "Modo autónomo (--allow-edits)")
            .on_hover_text("Lo activas tú al arrancar; edita sin aprobación por operación, con undo exacto y línea roja");
        let (descubrimiento, snippets) =
            ws::estado_mcp(self.espacio, journal.as_deref(), estado.autonomo_snippet);
        ui.collapsing(ws::resumen_descubrimiento(&descubrimiento), |ui| {
            if let Some(entra) = descubrimiento["entra"].as_array() {
                for herramienta in entra {
                    ui.small(format!(
                        "{} — {}",
                        herramienta["herramienta"].as_str().unwrap_or_default(),
                        herramienta["descripcion"].as_str().unwrap_or_default()
                    ));
                }
            }
            if let Some(no_entra) = descubrimiento["no_entra"].as_array() {
                for herramienta in no_entra {
                    ui.small(format!(
                        "{} se abstiene: {}",
                        herramienta["herramienta"].as_str().unwrap_or_default(),
                        herramienta["motivo"].as_str().unwrap_or_default()
                    ));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (clave, nombre) in [
                ("claude_code", "Claude Code"),
                ("codex", "Codex"),
                ("muse", "Muse"),
            ] {
                if ui
                    .small_button(nombre)
                    .on_hover_text("Copiar snippet MCP")
                    .clicked()
                {
                    let texto = serde_json::to_string_pretty(&snippets[clave]).unwrap_or_default();
                    ui.ctx().copy_text(texto);
                    estado.aviso = format!("Snippet {nombre} copiado.");
                }
            }
            if ui.small_button("Conexiones").clicked() {
                if let Err(e) = self.abrir_conexiones() {
                    estado.aviso = e.to_string();
                }
            }
        });
        ui.small("douno-studio mcp-stdio [montaje [--allow-edits]]");
    }
}

#[cfg(test)]
#[test]
fn espacios_motion_vfx_3d_ia_pintados_y_conmutables() {
    // Los cuatro espacios se pintan en Gráficos y conmutar entre
    // ellos no pierde cursor ni selección (mismo documento).
    let dir = std::env::temp_dir().join(format!(
        "studio-ws-mv3d-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let mut w = Workspace::new(String::new(), dir.join("cache"));
    w.frame = 7;
    w.selection = Some("clip-1".into());
    w.room.page = Page::Graphics;
    let ctx = egui::Context::default();
    crate::desktop_ui::apply(&ctx);
    let draw = |w: &mut Workspace, events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
            events,
            ..Default::default()
        };
        ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let mut action = None;
                let mut seek = false;
                w.ws_motion_vfx_3d(ui, false, &mut action, &mut seek);
                assert!(action.is_none(), "pintar no journala nada");
            });
        })
    };
    let punto = |output: &egui::FullOutput, label: &str| {
        output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("«{label}» no está pintado en Gráficos"))
    };
    let salida = draw(&mut w, vec![]);
    for label in ["Motion", "VFX nodal", "3D", "IA / MCP", "Capas"] {
        punto(&salida, label);
    }
    for (label, dominio) in [
        ("VFX nodal", ws::DominioWs::Vfx),
        ("3D", ws::DominioWs::TresD),
        ("IA / MCP", ws::DominioWs::Ia),
        ("Motion", ws::DominioWs::Motion),
    ] {
        let salida = draw(&mut w, vec![]);
        let pos = punto(&salida, label);
        for pressed in [true, false] {
            draw(
                &mut w,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert_eq!(w.ws_mv3d.dominio, dominio, "pestaña {label}");
        assert_eq!(w.frame, 7);
        assert_eq!(w.selection.as_deref(), Some("clip-1"));
    }
    drop(w);
    std::fs::remove_dir_all(dir).unwrap();
}
