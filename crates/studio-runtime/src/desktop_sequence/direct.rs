//! Shortcuts over existing commands. Drafts retain the original keyed and optical data.
use super::*;
use crate::desktop_ui::tokens as ink;
use studio::timeline_effects::{Motion, Param};

pub(super) fn primary(title: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(title).strong().size(13.).color(ink::PRIMARIO_TEXTO))
        .min_size(Vec2::new(94., 28.))
        .fill(ink::ACCENT)
        .stroke(Stroke::NONE)
}

pub(super) fn amount(
    ui: &mut egui::Ui,
    label: &str,
    value: f64,
    lo: f64,
    hi: f64,
    unit: &str,
    neutral: f64,
) -> Option<f64> {
    let mut edit = value;
    ui.push_id(label, |ui| {
        ui.horizontal(|ui| {
            let wide = ui.available_width() >= 245.;
            let hit = ui.add_sized(
                [if wide { 79. } else { 63. }, 20.],
                egui::Label::new(label)
                    .truncate()
                    .sense(egui::Sense::click()),
            );
            let reset = hit
                .on_hover_text("Doble clic para restablecer")
                .double_clicked();
            ui.spacing_mut().slider_width =
                (ui.available_width() - if wide { 92. } else { 72. }).max(26.);
            let slider = ui.add(egui::Slider::new(&mut edit, lo..=hi).show_value(false));
            let drag = ui.add(
                egui::DragValue::new(&mut edit)
                    .speed((hi - lo) / 1000.)
                    .range(lo..=hi)
                    .max_decimals(2)
                    .suffix(unit),
            );
            if reset {
                Some(neutral)
            } else if slider.changed() || drag.changed() {
                Some(edit)
            } else {
                None
            }
        })
        .inner
    })
    .inner
}

pub(super) fn transform(
    ui: &mut egui::Ui,
    m: &mut Motion,
    saved: &Motion,
    locked: bool,
    id: &str,
    source: &str,
) -> Option<Action> {
    let mut command = None;
    ui.separator();
    ui.add_enabled_ui(!locked, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Transformar");
            if ui.small_button("Centrar").clicked() {
                if !m.channels.contains_key(&Param::X) {
                    m.x_ppm = 0;
                }
                if !m.channels.contains_key(&Param::Y) {
                    m.y_ppm = 0;
                }
            }
            if ui
                .add_enabled(
                    !m.channels.contains_key(&Param::Scale),
                    egui::Button::new("115 %").small(),
                )
                .on_hover_text("Acercar al 115 %")
                .clicked()
            {
                m.zoom_ppm = 1_150_000;
            }
        });
        let mut auto = false;
        for (key, label, raw, unit, neutral) in [
            (Param::Scale, "Escala", m.zoom_ppm as i32, " %", 100.),
            (Param::X, "Posición X", m.x_ppm, " %", 0.),
            (Param::Y, "Posición Y", m.y_ppm, " %", 0.),
            (Param::Rotation, "Giro", m.rotation_mdeg, "°", 0.),
            (Param::Opacity, "Opacidad", m.opacity_ppm as i32, " %", 100.),
        ] {
            if m.channels.contains_key(&key)
                || (key == Param::Opacity && !m.opacity_keys.is_empty())
            {
                ui.small(format!("{label}   ·   Con fotogramas clave"));
                auto = true;
                continue;
            }
            let scale = if key == Param::Rotation {
                1000.
            } else {
                10000.
            };
            let range = key.range();
            if let Some(value) = amount(
                ui,
                label,
                raw as f64 / scale,
                *range.start() as f64 / scale,
                *range.end() as f64 / scale,
                unit,
                neutral,
            ) {
                let v = (value * scale).round() as i32;
                match key {
                    Param::X => m.x_ppm = v,
                    Param::Y => m.y_ppm = v,
                    Param::Scale => m.zoom_ppm = v as u32,
                    Param::Rotation => m.rotation_mdeg = v,
                    Param::Opacity => m.opacity_ppm = v as u32,
                }
            }
        }
        if auto {
            ui.small("Ajusta la animación en Movimiento.");
        }
        if let Some(v) = amount(
            ui,
            "Exposición",
            m.exposure_milli_ev as f64 / 1000.,
            -4.,
            4.,
            " EV",
            0.,
        ) {
            m.exposure_milli_ev = (v * 1000.).round() as i32;
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(*m != *saved, primary("Aplicar al clip"))
                .on_hover_text("Guarda estos ajustes juntos · Ctrl+Z para deshacer")
                .clicked()
            {
                command = Some(Action::Edit {
                    ops: vec![Edit::SetMotion {
                        id: id.into(),
                        source_sha256: source.into(),
                        motion: m.clone(),
                    }],
                });
            }
            if ui
                .add_enabled(*m != *saved, egui::Button::new("Descartar"))
                .on_hover_text("Volver al último ajuste guardado del clip")
                .clicked()
            {
                *m = saved.clone();
            }
        });
    });
    command
}

pub(super) fn track_label(p: &egui::Painter, r: Rect, locked: bool, name: &str, audio: bool) {
    let col = if locked { ink::ACCENT_TEXT } else { ink::MUTED };
    // Icono de rol en pistas de imagen: marco de fotograma (video) o
    // T de título (gráficos, nombre con G). El audio ya lleva M/S.
    if !audio {
        let c = r.left_center() + Vec2::new(10., 0.);
        let trazo = Stroke::new(1.3, ink::MUTED);
        if name.starts_with('G') {
            p.line_segment([c + Vec2::new(-5., -5.), c + Vec2::new(5., -5.)], trazo);
            p.line_segment([c + Vec2::new(0., -5.), c + Vec2::new(0., 5.)], trazo);
        } else {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(12., 9.)),
                1.5,
                trazo,
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-2., -2.5),
                    c + Vec2::new(-2., 2.5),
                    c + Vec2::new(3., 0.),
                ],
                ink::MUTED,
                Stroke::NONE,
            ));
        }
    }
    p.text(
        if audio {
            r.left_center() + Vec2::new(11., 0.)
        } else {
            r.center() + Vec2::new(6., 0.)
        },
        egui::Align2::CENTER_CENTER,
        name,
        egui::FontId::monospace(13.),
        ink::TEXT,
    );
    let c = r.right_center() - Vec2::new(if audio { 8. } else { 12. }, -2.);
    p.rect_filled(Rect::from_center_size(c, Vec2::new(10., 8.)), 1.5, col);
    let x = c.x + if locked { 0. } else { 5. };
    let a = c.y - 3.;
    p.line(
        vec![
            egui::pos2(x - 3., a),
            egui::pos2(x - 3., a - 3.),
            egui::pos2(x - 1., a - 5.),
            egui::pos2(x + 1., a - 5.),
            egui::pos2(x + 3., a - 3.),
            egui::pos2(x + 3., a),
        ],
        Stroke::new(1.4, col),
    );
}

/// All contextual operations address the clicked instance, even for a
/// previously selected group. The journal still checks locks and A/V links.
pub(super) fn clip_menu(
    res: &egui::Response,
    v: &View,
    i: &douno_core::project_v2::Item,
    at: i64,
    video: bool,
    track_locked: bool,
    action: &mut Option<Action>,
    error: &mut Option<String>,
) -> bool {
    let id = &i.id;
    let (a, b) = (i.timeline.start.ticks, i.timeline.end_exclusive.ticks);
    let mut reveal = false;
    let unlocked = !track_locked && !i.locked;
    res.context_menu(|ui| components::menu_acotado(ui, |ui| {
        if matches!(i.source, Source::Media(_)) && ui.button("Ver en origen").clicked() {
            reveal = true;
            ui.close_menu();
        }
        if video {
            ui.separator();
            ui.add_enabled_ui(unlocked && a < at && at < b, |ui| {
                if ui.button("Dividir aquí").clicked() {
                    *action = Some(Action::Edit {
                        ops: vec![Edit::SplitVideo {
                            id: id.clone(),
                            at_frame: at,
                            new_id: format!("v:split-{}-{}", v.status.revision, at),
                        }],
                    });
                    ui.close_menu();
                }
                for (label, start_frame, end_frame) in
                    [("Quitar antes", at, b), ("Quitar después", a, at)]
                {
                    if ui.button(label).clicked() {
                        *action = Some(Action::Edit {
                            ops: vec![Edit::TrimVideo {
                                id: id.clone(),
                                start_frame,
                                end_frame,
                            }],
                        });
                        ui.close_menu();
                    }
                }
            });
            if ui
                .add_enabled(
                    !track_locked,
                    egui::Button::new(if i.locked {
                        "Desbloquear grupo"
                    } else {
                        "Bloquear grupo"
                    }),
                )
                .clicked()
            {
                *action = Some(Action::Edit {
                    ops: vec![Edit::SetLocked {
                        id: id.clone(),
                        locked: !i.locked,
                    }],
                });
                ui.close_menu();
            }
        }
        ui.separator();
        if ui
            .add_enabled(unlocked, egui::Button::new("Borrar clip"))
            .on_hover_text("Incluye el audio vinculado")
            .clicked()
        {
            match studio::editorial_tools::selection_action(&v.document, &[id.clone()].into(), None)
            {
                Ok(op) => *action = Some(op),
                Err(e) => *error = Some(e.to_string()),
            }
            ui.close_menu();
        }
    }));
    reveal
}

impl Workspace {
    pub(super) fn match_source(&mut self, id: &str) {
        let Some(v) = &self.view else { return };
        let seq = &v.document.sequence;
        let Some(i) = seq
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
        else {
            return;
        };
        let Source::Media(k) = &i.source else { return };
        let Some(name) = self.room.bin.name(k).map(str::to_owned) else {
            self.room.error = Some("Esta fuente no está en Medios.".into());
            return;
        };
        self.room.bin.select(k.clone(), v);
        let n = self.room.bin.output;
        let fps = seq.profile.fps;
        let sample = |t: i64| studio::timeline_effects::content_frame(t.max(0) as u64, fps);
        let start = sample(i.source_range.start.ticks).min(n - 1);
        let end = sample(i.source_range.end_exclusive.ticks).clamp(start + 1, n);
        let local = (self.frame as i64 - i.timeline.start.ticks).max(0) as u64;
        let len = (i.timeline.end_exclusive.ticks - i.timeline.start.ticks).max(1) as u64;
        self.room.bin.input = start;
        self.room.bin.output = end;
        self.room.source = Default::default();
        self.room.source.active = true;
        self.room.source.frame = start + local.min(len - 1) * (end - start) / len;
        self.room.player = None;
        self.room.pane = 0;
        self.room.notice = Some(format!("Origen · {name}   ·   {} cuadros", end - start));
        if self.room.page == Page::Delivery {
            self.room.page = Page::Edit;
        }
    }
}

pub(super) fn audio_switches(
    ui: &egui::Ui,
    rect: Rect,
    id: &str,
    mix: &mut studio::sequence_audio::Mix,
    busy: bool,
) -> bool {
    let mut changed = false;
    for (idx, name, hint) in [
        (0, "M", "Silenciar pista en la mezcla"),
        (1, "S", "Solo · escucha de esta pista"),
    ] {
        let c = rect.left_center() + egui::vec2(31. + idx as f32 * 17., 0.);
        let button = Rect::from_center_size(c, egui::vec2(16., 22.));
        let r = ui
            .interact(
                button,
                ui.id().with(("listen", id, idx)),
                egui::Sense::click(),
            )
            .on_hover_text(hint);
        if !busy && r.clicked() {
            let t = mix.tracks.entry(id.into()).or_default();
            if idx == 0 {
                t.mute = !t.mute;
                if t.mute {
                    t.solo = false;
                }
            } else {
                t.solo = !t.solo;
                if t.solo {
                    t.mute = false;
                }
            }
            changed = true;
        }
        let active = mix
            .tracks
            .get(id)
            .is_some_and(|t| if idx == 0 { t.mute } else { t.solo });
        let col = if idx == 0 { ink::WARNING } else { ink::ACCENT };
        let p = ui.painter();
        p.rect_filled(
            button,
            3.,
            if active {
                col
            } else if r.hovered() {
                ink::HOVER
            } else {
                ink::CANVAS
            },
        );
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            name,
            egui::FontId::monospace(11.),
            if active { ink::CANVAS } else { ink::TEXT },
        );
    }
    changed
}

pub(super) fn guide(ui: &mut egui::Ui) {
    components::heading(ui, "Primeros pasos");
    ui.add_space(6.);
    for (step, body) in [
        (
            "1   Importar",
            "Arrastra archivos a la ventana. El primer clip entra en la línea de tiempo.",
        ),
        (
            "2   Elegir la toma",
            "Haz clic en una miniatura y marca la entrada y la salida con I y O.",
        ),
        (
            "3   Editar",
            "Arrastra a una pista. Mueve los bordes para recortar o usa Ctrl+K para cortar.",
        ),
        (
            "4   Exportar",
            "Usa Ctrl+E para elegir el destino del video o guardar un fotograma.",
        ),
    ] {
        ui.label(RichText::new(step).color(ink::ACCENT_TEXT));
        ui.label(body);
        ui.add_space(7.);
    }
    ui.separator();
    ui.small("Los cortes quedan en el proyecto. Conserva los archivos originales en su ubicación.");
}

fn preset(ui: &mut egui::Ui, label: &str, profile: &str, size: Vec2) -> bool {
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let hover = response.hovered();
    let (w, h) = studio::dimensions(profile).unwrap_or((1920, 1080));
    let col = if hover { ink::ACCENT } else { ink::TEXT };
    let painter = ui.painter();
    painter.rect_filled(r, 8., if hover { ink::HOVER } else { ink::PANEL });
    painter.rect_stroke(
        r,
        8.,
        Stroke::new(
            1.,
            if hover {
                ink::ACCENT_BORDER
            } else {
                ink::BORDER
            },
        ),
        egui::StrokeKind::Inside,
    );
    let rect_size = egui::vec2(w as f32, h as f32) * (size.y * 0.39 / (w.max(h) as f32));
    let center = r.center_top() + egui::vec2(0., size.y * 0.32);
    let icon = Rect::from_center_size(center, rect_size);
    painter.rect_filled(icon, 3., ink::CANVAS);
    painter.rect_stroke(
        icon,
        3.,
        Stroke::new(1.5, ink::ACCENT),
        egui::StrokeKind::Inside,
    );
    for d in [egui::vec2(4., 0.), egui::vec2(0., 4.)] {
        painter.line_segment([center - d, center + d], Stroke::new(1.25, ink::ACCENT));
    }
    for (dy, text, font, color) in [
        (35., label.to_owned(), 14., col),
        (15., format!("{w} × {h}"), 11., ink::MUTED),
    ] {
        painter.text(
            r.center_bottom() - Vec2::new(0., dy),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(font),
            color,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Crear una secuencia vacía a 30 fps")
        .clicked()
}

impl Workspace {
    pub(super) fn presets(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.add_space(7.);
        components::heading(ui, "Crear proyecto");
        ui.add_space(5.);
        let width = ui.available_width();
        if width < 590. {
            ui.small("Elige el formato en Nuevo o importa en Full HD con Ctrl+I.");
            return;
        }
        let size = Vec2::new(
            ((width - 4. * ui.spacing().item_spacing.x) / 5.).floor(),
            (ui.available_height() - 27.).clamp(100., 145.),
        );
        ui.horizontal(|ui| {
            for (label, profile) in [
                ("Horizontal", "16:9"),
                ("Vertical", "9:16"),
                ("Cuadrado", "1:1"),
                ("HD", "720p"),
                ("4K UHD", "4k"),
            ] {
                if preset(ui, label, profile, size) {
                    self.new_project(ctx, profile);
                }
            }
        });
        ui.small("Elige un formato para empezar en blanco. Si importas directamente, el proyecto se crea en Full HD horizontal.");
    }
}
