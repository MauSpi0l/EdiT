use super::*;
use douno_linear_render::layer_fx::progress;
use studio::timeline_effects::{Blend, Interpolation as E, Lens, Matte, Motion, Param, Point};
/// Lienzo de curvas: valor y velocidad se reparten `alto` (el alto
/// del dock junto al visor), no dos tiras fijas de 48 px. La curva
/// es la superficie protagonista de Motion; las etiquetas van
/// dentro del propio lienzo, sin filas de texto encima.
pub(super) fn graph(ui: &mut egui::Ui, e: E, alto: f32) {
    let alto = alto.clamp(96., 420.);
    for speed in [false, true] {
        let (r, _) = ui.allocate_exact_size(
            Vec2::new(ui.available_width().max(80.), alto / 2.),
            egui::Sense::hover(),
        );
        let p = ui.painter_at(r);
        p.rect_filled(r, 3., crate::desktop_ui::tokens::GRAFITO_3);
        p.text(
            r.left_top() + Vec2::new(6., 4.),
            egui::Align2::LEFT_TOP,
            if speed { "Velocidad" } else { "Valor" },
            egui::FontId::proportional(10.),
            crate::desktop_ui::tokens::MUTED,
        );
        let values: Vec<_> = (0..=96)
            .map(|i| {
                let t = i as f32 / 96.;
                if speed {
                    let a = (t - 0.002).max(0.);
                    let b = (t + 0.002).min(1.);
                    (progress(e, b) - progress(e, a)) / (b - a)
                } else {
                    progress(e, t)
                }
            })
            .collect();
        let lo = values.iter().copied().fold(0., f32::min);
        let hi = values.iter().copied().fold(1., f32::max);
        let y = |v: f32| r.bottom() - 3. - (v - lo) / (hi - lo) * (r.height() - 6.);
        p.hline(r.x_range(), y(0.), Stroke::new(1., crate::desktop_ui::tokens::GRAFITO_BORDE));
        p.add(egui::Shape::line(
            values
                .iter()
                .enumerate()
                .map(|(i, v)| egui::pos2(r.left() + r.width() * i as f32 / 96., y(*v)))
                .collect(),
            Stroke::new(1.6, crate::desktop_ui::tokens::IRIS),
        ));
    }
}
pub(super) fn easing(ui: &mut egui::Ui, e: &mut E, alto_lienzo: f32) {
    ui.horizontal_wrapped(|ui| {
        for (name, preset) in [
            ("Lineal", E::Linear),
            ("Mantener", E::Hold),
            ("Entrada", E::Bezier([420000, 0, 1000000, 1000000])),
            ("Salida", E::Bezier([0, 0, 580000, 1000000])),
            ("Suave", E::Bezier([420000, 0, 580000, 1000000])),
            ("Cuadrática", E::Bezier([333333, 0, 666667, 333333])),
            ("Cúbica", E::Bezier([333333, 0, 666667, 0])),
            ("Rebote", E::Bounce),
            ("Elástica", E::Elastic),
        ] {
            ui.selectable_value(e, preset, name);
        }
    });
    if let E::Bezier(h) = e {
        for (i, name) in ["Salida A", "Entrada B"].iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(*name);
                for j in 0..2 {
                    ui.add(
                        egui::DragValue::new(&mut h[2 * i + j])
                            .range(0..=1000000)
                            .speed(1000.)
                            .prefix(["X ", "Y "][j]),
                    );
                }
            });
        }
    }
    graph(ui, *e, alto_lienzo);
}
/// Sección del panel experto: catálogo vivo y accionable. Cada
/// operación trae su botón «Usar»: al pulsarlo se abre su
/// formulario tipado (inicio, duración, texto, color, opción o
/// archivo, en lenguaje de editor) y «Aplicar» entra al journal
/// como edición deshacible con motivos, o se abstiene nombrando el
/// insumo que falta (`studio::catalogo_aplicar`). Ningún JSON llega
/// a la persona; la clase solo se nombra en el detalle técnico de
/// DOUNO. En Luma se ve lo esencial; DOUNO revela parámetros,
/// abstenciones y detalle técnico sin perder el formulario abierto.
fn panel_experto(
    ui: &mut egui::Ui,
    ctx_catalogo: &studio::catalogo_aplicar::ContextoCatalogo,
    douno: bool,
) -> Option<studio::commands::Action> {
    use crate::desktop_ui::tokens;
    use studio::catalogo_aplicar::{
        CampoFormulario, FormularioCatalogo, ResultadoCatalogo, ViaCatalogo,
    };
    let mut aplicar = None;
    ui.collapsing("Todo lo que puedes hacer", |ui| {
        ui.small(tokens::MARCA);
        let ops = studio::superficie_importar::catalogo_accionable();
        let form_id = ui.id().with("catalogo-formulario");
        let mensaje_id = ui.id().with("catalogo-mensaje");
        let mut formulario = ui
            .ctx()
            .data(|d| d.get_temp::<FormularioCatalogo>(form_id));
        let mensaje = ui
            .ctx()
            .data(|d| d.get_temp::<String>(mensaje_id))
            .unwrap_or_default();
        for op in &ops {
            let activa = formulario
                .as_ref()
                .is_some_and(|f| f.clase == op.clase);
            ui.horizontal_wrapped(|ui| {
                let nombre = if activa {
                    egui::RichText::new(op.nombre.clone()).color(tokens::IRIS).strong()
                } else {
                    egui::RichText::new(op.nombre.clone()).color(tokens::IRIS)
                };
                ui.label(nombre);
                if ui
                    .selectable_label(activa, if activa { "Abierta" } else { "Usar" })
                    .clicked()
                    && !activa
                {
                    formulario = Some(studio::catalogo_aplicar::formulario_para(
                        &op.clase,
                        ctx_catalogo,
                    ));
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(mensaje_id, String::new());
                    });
                }
            });
            if douno {
                ui.small(&op.parametros);
                ui.colored_label(tokens::MUTED, format!("se abstiene si: {}", op.abstencion));
            }
            if activa {
                let mut cerrar = false;
                if let Some(f) = &mut formulario {
                    ui.indent(op.clase.clone(), |ui| {
                        for campo in studio::catalogo_aplicar::campos_de(&op.clase) {
                            match campo {
                                CampoFormulario::Inicio => {
                                    ui.add(
                                        egui::DragValue::new(&mut f.inicio)
                                            .range(0..=ctx_catalogo.frames_secuencia.max(1))
                                            .prefix("Entra en el cuadro "),
                                    );
                                }
                                CampoFormulario::Duracion => {
                                    ui.add(
                                        egui::DragValue::new(&mut f.duracion)
                                            .range(1..=3600)
                                            .prefix("Duración (cuadros) "),
                                    );
                                }
                                CampoFormulario::Texto(etiqueta) => {
                                    ui.label(*etiqueta);
                                    ui.text_edit_singleline(&mut f.texto);
                                }
                                CampoFormulario::TextoLargo(etiqueta) => {
                                    ui.label(*etiqueta);
                                    ui.add(
                                        egui::TextEdit::multiline(&mut f.texto_largo)
                                            .desired_rows(4),
                                    );
                                }
                                CampoFormulario::Valor(etiqueta) => {
                                    ui.add(
                                        egui::DragValue::new(&mut f.valor)
                                            .speed(0.5)
                                            .prefix(format!("{etiqueta} ")),
                                    );
                                }
                                CampoFormulario::Color => {
                                    ui.horizontal(|ui| {
                                        ui.label("Color");
                                        ui.color_edit_button_srgb(&mut f.color);
                                    });
                                }
                                CampoFormulario::Opcion(etiqueta, opciones) => {
                                    ui.label(*etiqueta);
                                    ui.horizontal_wrapped(|ui| {
                                        for opcion in *opciones {
                                            let etiqueta_opcion =
                                                if op.clase == "entrega_nativa" {
                                                    studio::entrega_gui::nombre_preset(opcion)
                                                } else {
                                                    opcion.to_string()
                                                };
                                            ui.selectable_value(
                                                &mut f.opcion,
                                                opcion.to_string(),
                                                etiqueta_opcion,
                                            );
                                        }
                                    });
                                }
                                CampoFormulario::Ruta(etiqueta) => {
                                    ui.label(*etiqueta);
                                    ui.text_edit_singleline(&mut f.ruta);
                                }
                                CampoFormulario::Interruptor(etiqueta) => {
                                    ui.checkbox(&mut f.interruptor, *etiqueta);
                                }
                            }
                        }
                        match studio::catalogo_aplicar::via_de(&op.clase) {
                            Some(ViaCatalogo::AbstieneNombrada) => {
                                if let Some(motivo) =
                                    studio::catalogo_aplicar::motivo_abstencion(&op.clase)
                                {
                                    ui.colored_label(tokens::WARNING, motivo);
                                }
                            }
                            _ => {
                                ui.small("Se previsualiza con sus motivos y se puede deshacer exacta.");
                            }
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Aplicar").clicked() {
                                match studio::catalogo_aplicar::aplicar_formulario(
                                    f,
                                    ctx_catalogo,
                                ) {
                                    ResultadoCatalogo::Aplicar(action) => {
                                        aplicar = Some(action);
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                mensaje_id,
                                                format!(
                                                    "«{}» aplicada al montaje; deshacer la retira exacta.",
                                                    op.nombre
                                                ),
                                            );
                                        });
                                    }
                                    ResultadoCatalogo::Abstencion { motivo, .. } => {
                                        ui.ctx().data_mut(|d| {
                                            d.insert_temp(
                                                mensaje_id,
                                                format!("No se aplicó: {motivo}"),
                                            );
                                        });
                                    }
                                }
                            }
                            if ui.small_button("Cerrar").clicked() {
                                cerrar = true;
                            }
                        });
                    });
                }
                if cerrar {
                    formulario = None;
                }
            }
        }
        if !mensaje.is_empty() {
            ui.colored_label(tokens::IRIS, &mensaje);
        }
        if douno {
            ui.collapsing("Detalle técnico avanzado", |ui| {
                for op in &ops {
                    ui.small(format!(
                        "{} · {}",
                        op.clase,
                        if op.en_journal {
                            "en el journal, con deshacer exacto"
                        } else {
                            "superficie del editor"
                        }
                    ));
                }
            });
        }
        ui.small("Cada operación se previsualiza con sus motivos, sin aprobación bloqueante, y se puede deshacer exacta.");
        // El formulario abierto sobrevive al conmutar Luma/DOUNO y
        // a cambiar de pestaña: vive en la sesión de la GUI.
        ui.ctx().data_mut(|d| match &formulario {
            Some(f) => {
                d.insert_temp(form_id, f.clone());
            }
            None => {
                d.remove_temp::<FormularioCatalogo>(form_id);
            }
        });
    });
    aplicar
}

/// Cómo se procesa el material, en el inspector: opciones en
/// lenguaje de editor, medición visible por material y abstención
/// de la opción vigente. Nombres canónicos, filas por operación y
/// digest viven en el detalle técnico desplegable (backend atrás).
/// Cambiar emite la op journalada (motivos + digest; undo exacto).
/// Filas y medición se cachean por solicitud + identidad del
/// material (ruta, tamaño, mtime): decidir y medir leen el material
/// y no deben correr en cada frame de la GUI.
fn selector_motor(
    ui: &mut egui::Ui,
    estado: &studio::panel_motor::EstadoMotor,
    materiales: &[(String, std::path::PathBuf)],
) -> Option<studio::commands::Edit> {
    use crate::desktop_ui::tokens;
    let mut op = None;
    let etiqueta_de = |nombre: &str| -> String {
        douno_media_io::motor::Motor::TODOS
            .iter()
            .find(|m| m.nombre() == nombre)
            .map(|m| m.etiqueta_editor().to_string())
            .unwrap_or_else(|| "Automático".into())
    };
    let titulo = format!(
        "Cómo se procesa tu material · {}",
        etiqueta_de(estado.solicitud.nombre())
    );
    ui.collapsing(titulo, |ui| {
        ui.small(tokens::MARCA);
        ui.horizontal_wrapped(|ui| {
            for nombre in studio::panel_motor::OPCIONES {
                let seleccionada = nombre == estado.solicitud.nombre();
                let texto = etiqueta_de(nombre);
                let etiqueta = if seleccionada {
                    egui::RichText::new(texto).color(tokens::IRIS).strong()
                } else {
                    egui::RichText::new(texto)
                };
                if ui.selectable_label(seleccionada, etiqueta).clicked() && !seleccionada {
                    match studio::panel_motor::op_motor(nombre) {
                        Ok(edit) => op = Some(edit),
                        Err(e) => {
                            ui.colored_label(tokens::WARNING, e.to_string());
                        }
                    }
                }
            }
        });
        let (desc, abst) = studio::panel_motor::descripcion(estado.solicitud.nombre());
        ui.small(desc);
        ui.colored_label(tokens::MUTED, format!("se abstiene: {abst}"));
        // Filas y medición, cacheadas por identidad del material.
        let clave = {
            let mut clave = estado.solicitud.nombre().to_string();
            for (_, ruta) in materiales {
                let meta = std::fs::metadata(ruta).ok();
                clave.push_str(&format!(
                    "|{}:{}:{}",
                    ruta.display(),
                    meta.as_ref().map_or(0, |m| m.len()),
                    meta.and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map_or(0, |d| d.as_secs())
                ));
            }
            clave
        };
        type Cache = (
            String,
            Vec<studio::panel_motor::FilaMotor>,
            Vec<serde_json::Value>,
        );
        let cache_id = ui.id().with("selector-motor-filas");
        let cache = ui.ctx().data(|d| d.get_temp::<Cache>(cache_id));
        let (filas, medicion) = match cache {
            Some((k, filas, medicion)) if k == clave => (filas, medicion),
            _ => {
                let filas = studio::panel_motor::filas(estado.solicitud, materiales);
                let medicion = studio::panel_motor::medicion(materiales);
                ui.ctx().data_mut(|d| {
                    d.insert_temp(cache_id, (clave, filas.clone(), medicion.clone()))
                });
                (filas, medicion)
            }
        };
        // Medición visible: qué es cada material, en lenguaje de editor.
        if materiales.is_empty() {
            ui.small("Sin material en la secuencia: al importar verás aquí su medición; la entrega ya se decide abajo.");
        }
        for m in &medicion {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    tokens::IRIS,
                    m["material"].as_str().unwrap_or_default(),
                );
                ui.small(m["resumen"].as_str().unwrap_or_default());
            });
        }
        let excepciones = filas.iter().filter(|f| f.excepcion).count();
        if excepciones > 0 {
            ui.colored_label(
                tokens::WARNING,
                format!(
                    "{excepciones} operación(es) pasan por compatibilidad, declaradas en el detalle técnico"
                ),
            );
        }
        ui.small("Nada cambia de manos en silencio: pedir una vía concreta o trabaja esa vía o se abstiene con motivo, y el cambio se puede deshacer.");
        ui.collapsing("Detalle técnico avanzado", |ui| {
            ui.small(format!(
                "solicitud {} · {}",
                estado.solicitud.nombre(),
                if estado.journalado {
                    "registrada"
                } else {
                    "automática por defecto, sin registro"
                }
            ));
            if let Some(digest) = &estado.digest {
                ui.small(format!(
                    "digest {}…",
                    &digest[..12.min(digest.len())]
                ));
            }
            for fila in &filas {
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("{} · {}", fila.material, fila.operacion));
                    match &fila.motor {
                        Some(motor) if fila.excepcion => {
                            ui.colored_label(
                                tokens::WARNING,
                                format!("→ {motor} (excepción declarada)"),
                            );
                        }
                        Some(motor) => {
                            ui.colored_label(tokens::IRIS, format!("→ {motor}"));
                        }
                        None => {
                            ui.colored_label(tokens::WARNING, "→ se abstiene");
                        }
                    }
                });
                ui.colored_label(tokens::MUTED, &fila.motivo);
            }
        });
    });
    op
}
pub fn show(
    ui: &mut egui::Ui,
    m: &mut Motion,
    at: Option<u64>,
    n: u64,
    source: u64,
    motor: &studio::panel_motor::EstadoMotor,
    materiales: &[(String, std::path::PathBuf)],
    ctx_catalogo: &studio::catalogo_aplicar::ContextoCatalogo,
    douno: bool,
) -> Option<studio::commands::Action> {
    let op_motor = selector_motor(ui, motor, materiales)
        .map(|edit| studio::commands::Action::Edit { ops: vec![edit] });
    // «Usar» abre el formulario de la operación y «Aplicar» entra
    // al journal (o se abstiene nombrando lo que falta).
    let op_catalogo = panel_experto(ui, ctx_catalogo, douno);
    let op = op_catalogo.or(op_motor);
    masks(ui, m, at);
    stack(ui, m);
    ui.collapsing("Ancla · PiP · Ken Burns", |ui| {
        for (i, name) in ["Ancla X", "Ancla Y"].iter().enumerate() {
            let mut v = m.optics.anchor[i] as f32 / 10000.;
            if ui
                .add(egui::Slider::new(&mut v, 0.0..=100.).text(*name))
                .changed()
            {
                m.optics.anchor[i] = (v * 10000.).round() as i32;
            }
        }
        ui.small("Los presets reemplazan X, Y y escala. PiP usa una pista superior existente.");
        ui.horizontal_wrapped(|ui| {
            for (label, x, y) in [
                ("↖", -325000, -325000),
                ("↗", 325000, -325000),
                ("↙", -325000, 325000),
                ("↘", 325000, 325000),
            ] {
                if ui.button(label).clicked() {
                    for p in [Param::X, Param::Y, Param::Scale] {
                        m.channels.remove(&p);
                    }
                    m.optics.anchor = [500000; 2];
                    m.x_ppm = x;
                    m.y_ppm = y;
                    m.zoom_ppm = 250000;
                }
            }
        });
        for (label, reverse) in [("Ken Burns · acercar", false), ("Ken Burns · alejar", true)] {
            if ui.add_enabled(n > 1, egui::Button::new(label)).clicked() {
                m.optics.anchor = [500000; 2];
                for (p, a, b) in [
                    (Param::X, 0, 60000),
                    (Param::Y, 0, -30000),
                    (Param::Scale, 1000000, 1250000),
                ] {
                    let c = m.channels.entry(p).or_default();
                    c.content = false;
                    c.points = [false, true]
                        .map(|end| Point {
                            frame: if end { n - 1 } else { 0 },
                            end,
                            value: if end ^ reverse { b } else { a },
                            ease: E::Bezier([420000, 0, 580000, 1000000]),
                        })
                        .to_vec();
                }
            }
        }
    });
    ui.collapsing("Animación · curvas por parámetro", |ui| {
        let Some(at) = at else {
            ui.small("Sitúa el cursor dentro del clip.");
            return;
        };
        for (p, label, value) in [
            (Param::X, "Horizontal", m.x_ppm),
            (Param::Y, "Vertical", m.y_ppm),
            (Param::Scale, "Escala", m.zoom_ppm as i32),
            (Param::Rotation, "Rotación", m.rotation_mdeg),
            (Param::Opacity, "Opacidad", m.opacity_ppm as i32),
        ] {
            if p == Param::Opacity && !m.opacity_keys.is_empty() {
                continue;
            }
            ui.push_id(p as u8, |ui| {
                let mut active = m.channels.contains_key(&p);
                if ui.checkbox(&mut active, label).changed() {
                    if active {
                        m.channels.entry(p).or_default().put(
                            Point {
                                frame: at,
                                end: false,
                                value,
                                ease: E::Linear,
                            },
                            n,
                        )
                    } else {
                        m.channels.remove(&p);
                    }
                }
                let Some(c) = m.channels.get_mut(&p) else {
                    return;
                };
                if c.points.len() == 1 {
                    let k = &mut c.points[0];
                    if ui.checkbox(&mut c.content, "Tiempo de fuente").changed() {
                        k.frame = at + if c.content { source } else { 0 };
                        k.end = false
                    }
                }
                let t = at + if c.content { source } else { 0 };
                let pos = |k: &Point| if k.end { n - 1 } else { k.frame };
                let i = c.points.partition_point(|k| pos(k) <= t).saturating_sub(1);
                let k = &c.points[i];
                let exact = pos(k) == t;
                let evaluated = if let Some(b) = c.points.get(i + 1) {
                    let u = progress(
                        k.ease,
                        t.saturating_sub(pos(k)) as f32 / (pos(b) - pos(k)) as f32,
                    );
                    k.value as f32 + (b.value - k.value) as f32 * u
                } else {
                    k.value as f32
                };
                let mut v = evaluated / p.unit();
                let ease = k.ease;
                let end = exact && k.end;
                let (save, remove) = ui
                    .horizontal(|ui| {
                        let changed = ui
                            .add(
                                egui::DragValue::new(&mut v)
                                    .speed(if p == Param::Rotation { 0.5 } else { 0.001 })
                                    .prefix(format!("f{t} · ")),
                            )
                            .changed();
                        (
                            changed || ui.small_button("◆").clicked(),
                            ui.add_enabled(exact, egui::Button::new("−")).clicked(),
                        )
                    })
                    .inner;
                if save {
                    c.put(
                        Point {
                            frame: t,
                            end,
                            value: ((v * p.unit()).round() as i32)
                                .clamp(*p.range().start(), *p.range().end()),
                            ease,
                        },
                        n,
                    );
                }
                if remove {
                    c.points.remove(i);
                    if c.points.is_empty() {
                        m.channels.remove(&p);
                    }
                    return;
                }
                if let Some(k) = c.points.iter_mut().find(|k| pos(k) == t) {
                    // En el inspector las curvas van acotadas; el
                    // lienzo protagonista vive junto al visor.
                    ui.collapsing("Interpolación de salida", |ui| easing(ui, &mut k.ease, 160.));
                }
            });
        }
    });
    ui.collapsing("Fusión · recorte por color o luz", |ui| {
        let o = &mut m.optics;
        ui.add(egui::Slider::new(&mut o.lut_strength, 0..=1000).text("LUT LUMA Rec.709 ‰"));
        ui.horizontal_wrapped(|ui| {
            use Blend::*;
            for (mode, name) in [
                (Normal, "Normal"),
                (Multiply, "Multiplicar"),
                (Screen, "Pantalla"),
                (Overlay, "Superponer"),
                (Add, "Sumar"),
                (Difference, "Diferencia"),
                (Darken, "Oscurecer"),
                (Lighten, "Aclarar"),
                (Hue, "Tono"),
                (Saturation, "Saturación"),
                (Color, "Color"),
                (Luminosity, "Luminosidad"),
            ] {
                ui.selectable_value(&mut o.blend, mode, name);
            }
        });
        ui.checkbox(&mut o.gamma, "Mezcla sRGB · SDR CPU");
        ui.horizontal(|ui| {
            if ui.button("Sin clave").clicked() {
                o.matte = None
            }
            for (name, key) in [("Croma", Some([0, 255, 0])), ("Luma", None)] {
                if ui.button(name).clicked() {
                    o.matte = Some(Matte {
                        key,
                        threshold: if key.is_some() { 100 } else { 450 },
                        softness: 100,
                        despill: 800,
                        invert: false,
                    });
                }
            }
        });
        if let Some(k) = &mut o.matte {
            if let Some(c) = &mut k.key {
                ui.color_edit_button_srgb(c);
                ui.add(egui::Slider::new(&mut k.despill, 0..=1000).text("Descontaminar"));
            }
            ui.add(egui::Slider::new(&mut k.threshold, 0..=1000).text("Umbral"));
            ui.add(egui::Slider::new(&mut k.softness, 0..=1000).text("Suavidad"));
            ui.checkbox(&mut k.invert, "Invertir");
        }
    });
    ui.collapsing("Corrección de lente", |ui| {
        let mut on = m.optics.lens.is_some();
        if ui.checkbox(&mut on, "Activar").changed() {
            m.optics.lens = on.then_some(Lens {
                radial: [0; 3],
                tangent: [0; 2],
                zoom: 1000,
                vignette: 0,
            });
        }
        if let Some(l) = &mut m.optics.lens {
            for (v, name) in l
                .radial
                .iter_mut()
                .chain(&mut l.tangent)
                .zip(["k1", "k2", "k3", "p1", "p2"])
            {
                ui.add(
                    egui::DragValue::new(v)
                        .range(-10000..=10000)
                        .prefix(format!("{name} × 10⁻⁴   ")),
                );
            }
            ui.add(egui::Slider::new(&mut l.zoom, 1000..=4000).text("Zoom ‰"));
            ui.add(egui::Slider::new(&mut l.vignette, -1000..=1000).text("Viñeta ‰"));
        }
    });
    op
}
fn masks(ui: &mut egui::Ui, m: &mut Motion, at: Option<u64>) {
    use studio::timeline_effects::{Combine, PathDraft};
    ui.collapsing("Máscaras Bézier · clip o corrección", |ui| {
        if m.paths.len() < 4 {
            ui.horizontal(|ui| {
                for (label, ellipse) in [("+ Rectángulo", false), ("+ Elipse", true)] {
                    if ui.button(label).clicked() {
                        m.paths.push(PathDraft::new(ellipse));
                    }
                }
            });
        }
        let mut remove = None;
        for (i, p) in m.paths.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.strong(format!("Máscara {}", i + 1));
                    if ui.small_button("Eliminar").clicked() {
                        remove = Some(i)
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut p.mode, Combine::Add, "Sumar");
                    ui.selectable_value(&mut p.mode, Combine::Subtract, "Restar");
                    ui.selectable_value(&mut p.mode, Combine::Intersect, "Intersectar");
                });
                ui.checkbox(&mut p.local, "Limitar luz y color");
                ui.checkbox(&mut p.invert, "Invertir");
                ui.add(egui::Slider::new(&mut p.opacity, 0..=1000).text("Opacidad ‰"));
                ui.add(egui::Slider::new(&mut p.expand, -250..=250).text("Expansión ‰"));
                ui.add(egui::Slider::new(&mut p.feather, 0..=250).text("Difuminar ‰"));
                let Some(t) = at else { return };
                let mut j = p.points.partition_point(|k| k.0 <= t).saturating_sub(1);
                if p.points[j].0 != t {
                    if ui
                        .add_enabled(
                            p.points.len() < 64,
                            egui::Button::new(format!("Copiar forma anterior a f{t}")),
                        )
                        .clicked()
                    {
                        p.points.insert(j + 1, (t, p.points[j].1.clone()));
                        j += 1;
                    } else {
                        return;
                    }
                }
                if j > 0 && ui.small_button("Quitar clave de forma").clicked() {
                    p.points.remove(j);
                    return;
                }
                ui.collapsing(format!("Vértices · f{t} · unidades de 1/10000"), |ui| {
                    for (k, v) in p.points[j].1.iter_mut().enumerate() {
                        ui.push_id(k, |ui| {
                            ui.label(format!("Punto {}", k + 1));
                            for (i, xy) in v.iter_mut().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.label(["Posición", "Entrada", "Salida"][i]);
                                    for val in xy {
                                        ui.add(
                                            egui::DragValue::new(val)
                                                .range((if i == 0 { 0 } else { -10000 })..=10000)
                                                .speed(10.),
                                        );
                                    }
                                });
                            }
                        });
                    }
                });
            });
        }
        if let Some(i) = remove {
            m.paths.remove(i);
        }
    });
}

fn stack(ui: &mut egui::Ui, m: &mut Motion) {
    use douno_linear_render::clip_fx::Kind::Mosh;
    use douno_linear_render::clip_fx::{Cost, Edge, Fx, Range, MENU};
    let pinned = usize::from(m.stack.first().is_some_and(|f| f.kind == Mosh));
    ui.collapsing(format!("Efectos de vídeo · {}/16", m.stack.len()), |ui| {
        ui.small("SDR · CPU · después de transformar · fusión normal lineal");
        if m.stack.len() < 16 {
            let search_id=ui.id().with("luma-effect-search");
            let mut search=ui.ctx().data(|d|d.get_temp::<String>(search_id)).unwrap_or_default();
            ui.add(egui::TextEdit::singleline(&mut search).hint_text("Buscar efecto"));
            ui.ctx().data_mut(|d|d.insert_temp(search_id,search.clone()));
            egui::ScrollArea::vertical().id_salt("luma-effect-gallery").max_height(190.).show(ui,|ui|{
                ui.horizontal_wrapped(|ui|{
                    for &(kind,name) in MENU {
                        if kind==Mosh&&pinned!=0{continue;}
                        if !name.to_lowercase().contains(&search.to_lowercase()){continue;}
                        if crate::desktop_luma::effect_tile(ui,kind,name){
                            m.stack.insert(if kind==Mosh{0}else{m.stack.len()},Fx{kind,..Default::default()});
                            break;
                        }
                    }
                });
            });
        }
        let n = m.stack.len();
        let mut change = None;
        for (i, f) in m.stack.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                let name = MENU.iter().find(|x| x.0 == f.kind).unwrap().1;
                ui.horizontal(|ui| {
                    ui.checkbox(&mut f.enabled, name);
                    if i > pinned && ui.small_button("↑").clicked() {
                        change = Some((i, i - 1));
                    }
                    if i >= pinned && i + 1 < n && ui.small_button("↓").clicked() {
                        change = Some((i, i + 1));
                    }
                    if ui.small_button("Quitar").clicked() {
                        change = Some((i, i));
                    }
                });
                ui.collapsing("Ajustes", |ui| {
                    ui.add(egui::Slider::new(&mut f.mix, 0..=1000).text("Mezcla ‰"));
                    use douno_linear_render::clip_fx::Kind::*;
                    let kind = f.kind;
                    if kind==Mosh{
                      ui.small("Primero en la cadena. Reconstruir desde el inicio puede tardar al saltar.");
                      ui.add(egui::Slider::new(&mut f.amount,0..=1000).text("Refresco ‰"));
                    }
                    if matches!(
                        kind,
                        Sharpen
                            | Vignette
                            | Grain
                            | Bloom
                            | Shadow
                            | Outline
                            | Kaleido
                            | Aberration
                            | Barrel
                            | Flare
                            | Rays
                            | Leak
                            | Rain
                            | Snow
                            | Ash
                            | Wave
                            | Heat
                            | Displace
                            | Swirl
                            | Pinch
                            | Glitch
                            | Vhs
                    ) {
                        ui.add(egui::Slider::new(&mut f.amount, -1000..=1000).text("Intensidad"));
                    }
                    if kind == Kaleido {
                        ui.add(egui::Slider::new(&mut f.radius, 2..=32).text("Segmentos"));
                    } else if matches!(
                        kind,
                        Blur | Sharpen
                            | Vignette
                            | Grain
                            | Bloom
                            | Shadow
                            | Outline
                            | Mosaic
                            | Aberration
                            | Tilt
                            | Displace
                            | Swirl
                            | Pinch
                            | Glass
                            | Glitch
                            | Oil
                            | Watercolor
                            | Sketch
                            | Ascii
                    ) {
                        ui.add(egui::Slider::new(&mut f.radius, 1..=250).text("Tamaño"));
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut f.mask, "Máscara radial");
                        if matches!(
                            kind,
                            Shadow | Outline | Flare | Leak | Ash | Solid | Gradient
                        ) {
                            ui.color_edit_button_srgb(&mut f.color);
                        }
                        if matches!(
                            kind,
                            Grain | Rain | Snow | Ash | Heat | Glass | Glitch | Vhs | Watercolor
                        ) {
                            ui.add(egui::DragValue::new(&mut f.seed).prefix("Semilla "));
                        }
                    });
                    if f.mask
                        || matches!(
                            kind,
                            Vignette
                                | Mirror
                                | Kaleido
                                | Aberration
                                | Tilt
                                | Barrel
                                | Flare
                                | Rays
                                | Wave
                                | Heat
                                | Swirl
                                | Pinch
                                | Crt
                        )
                    {
                        for (i, (v, axis)) in f
                            .center
                            .iter_mut()
                            .zip(["Centro X ‰", "Centro Y ‰"])
                            .enumerate()
                        {
                            if f.mask || !(kind == Tilt && i == 0 || kind == Mirror && i == 1) {
                                ui.add(egui::Slider::new(v, 0..=1000).text(axis));
                            }
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        for (r, label) in [
                            (Range::All, "Todo"),
                            (Range::Lights, "Luces"),
                            (Range::Darks, "Sombras"),
                        ] {
                            ui.selectable_value(&mut f.range, r, label);
                        }
                    });
                    if f.descriptor(1080).cost != Cost::Point
                        && !matches!(kind, Mosh | Mosaic | Ascii | Glitch)
                    {
                        ui.horizontal_wrapped(|ui| {
                            for (e, label) in [
                                (Edge::Clamp, "Repetir"),
                                (Edge::Mirror, "Espejo"),
                                (Edge::Transparent, "Transparente"),
                            ] {
                                ui.selectable_value(&mut f.edge, e, label);
                            }
                        });
                    }
                });
            });
        }
        if let Some((i, j)) = change {
            if i == j {
                m.stack.remove(i);
            } else {
                m.stack.swap(i, j);
            }
        }
    });
}
