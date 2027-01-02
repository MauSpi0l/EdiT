//! Per-task arrangements belong to the workstation, never to a media journal.
use super::*;
use crate::desktop_ui::tokens as ink;
use egui::{Align2, FontId, Sense};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(super) enum Focus {
    #[default]
    Desk,
    Picture,
    Tracks,
}

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Layout {
    pub library: bool,
    pub inspector: bool,
    pub pair: bool,
    pub thirds: bool,
    pub safe: bool,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub row: u8,
}

impl Layout {
    /// Preset espacial del espacio (shell): cada espacio recuerda su
    /// distribución; el documento y el journal no se enteran.
    fn preset_workspace(espacio: shell::EspacioTrabajo) -> Self {
        let d = espacio.disposicion();
        Self {
            library: d.biblioteca,
            inspector: d.inspector,
            pair: d.doble_visor,
            thirds: false,
            safe: false,
            left: d.izquierda,
            right: d.derecha,
            top: d.superior,
            row: d.fila_pistas,
        }
    }
    fn preset(page: Page) -> Self {
        Self::preset_workspace(espacio_de_pagina(page))
    }
    /// Vista responsiva de la distribución guardada para este
    /// tamaño de ventana: no muta lo guardado; al crecer la
    /// ventana, biblioteca/inspector/doble visor vuelven solos.
    pub fn responsivo(mut self, espacio: shell::EspacioTrabajo, tamano: egui::Vec2) -> Self {
        let d = espacio.disposicion_responsiva(tamano.x, tamano.y);
        if shell::ModoResponsivo::de_tamano(tamano.x, tamano.y)
            != shell::ModoResponsivo::Completo
        {
            self.library = self.library && d.biblioteca;
            self.inspector = self.inspector && d.inspector;
            self.pair = self.pair && d.doble_visor;
            self.top = self.top.min(d.superior.max(0.52));
            if espacio != shell::EspacioTrabajo::Audio {
                self.row = self.row.min(d.fila_pistas.max(1));
            }
        }
        self
    }
    fn valid(&self) -> bool {
        (0.02..=0.5).contains(&self.left)
            && (0.02..=0.5).contains(&self.right)
            && (0.1..=0.99).contains(&self.top)
            && self.row <= 2
    }
    pub fn track_height(self, available: f32, n: usize, enlarged: bool) -> f32 {
        match self.row {
            1 => 34.,
            2 => 82.,
            _ => {
                ((available - 36.) / n.max(1) as f32).clamp(34., if enlarged { 120. } else { 88. })
            }
        }
    }
}

/// Espacio por defecto de cada página-motor. Motion/VFX/3D comparten
/// página con Gráficos/Edición, pero no distribución: por eso el
/// espacio vive aparte de la página en el shell.
pub(super) fn espacio_de_pagina(page: Page) -> shell::EspacioTrabajo {
    use shell::EspacioTrabajo as E;
    match page {
        Page::Assembly => E::Montaje,
        Page::Edit => E::Edicion,
        Page::Color => E::Color,
        Page::Audio => E::Audio,
        Page::Graphics => E::Motion,
        Page::Delivery => E::Exportacion,
    }
}

fn layout_vfx() -> Layout {
    Layout::preset_workspace(shell::EspacioTrabajo::Vfx)
}
fn layout_tres_d() -> Layout {
    Layout::preset_workspace(shell::EspacioTrabajo::TresD)
}

#[derive(Serialize, Deserialize)]
struct Desks {
    assembly: Layout,
    edit: Layout,
    color: Layout,
    audio: Layout,
    /// Heredado: la distribución guardada de Gráficos pasa a Motion.
    graphics: Layout,
    delivery: Layout,
    /// Nuevos espacios: un archivo anterior carga con su preset, sin
    /// perder las distribuciones ya guardadas de los demás.
    #[serde(default = "layout_vfx")]
    vfx: Layout,
    #[serde(default = "layout_tres_d")]
    tres_d: Layout,
}
impl Default for Desks {
    fn default() -> Self {
        Self {
            assembly: Layout::preset(Page::Assembly),
            edit: Layout::preset(Page::Edit),
            color: Layout::preset(Page::Color),
            audio: Layout::preset(Page::Audio),
            graphics: Layout::preset(Page::Graphics),
            delivery: Layout::preset(Page::Delivery),
            vfx: layout_vfx(),
            tres_d: layout_tres_d(),
        }
    }
}

/// Presets Motion/VFX/3D anteriores al lienzo protagonista
/// (biblioteca ancha + panel central de texto). Si la distribución
/// guardada es exactamente el preset viejo —nadie la arrastró— se
/// sustituye por el preset nuevo; cualquier ajuste propio se
/// respeta tal cual.
fn migrar_presets_mv3d(desks: &mut Desks) {
    let viejo = |izquierda: f32, derecha: f32, top: f32, row: u8| Layout {
        library: true,
        inspector: true,
        pair: false,
        thirds: false,
        safe: false,
        left: izquierda,
        right: derecha,
        top,
        row,
    };
    if desks.graphics == viejo(0.23, 0.30, 0.62, 1) {
        desks.graphics = Layout::preset_workspace(shell::EspacioTrabajo::Motion);
    }
    if desks.vfx == viejo(0.25, 0.28, 0.56, 0) {
        desks.vfx = Layout::preset_workspace(shell::EspacioTrabajo::Vfx);
    }
    if desks.tres_d == viejo(0.21, 0.27, 0.66, 1) {
        desks.tres_d = Layout::preset_workspace(shell::EspacioTrabajo::TresD);
    }
}

#[derive(Default)]
pub(super) struct Suite {
    desks: Desks,
    pub focus: Focus,
    generation: [u32; 8],
    pub dual_now: bool,
}
impl Suite {
    pub fn load(cache: &Path) -> Self {
        let file = cache.with_file_name("studio-layout-v1.json");
        let mut desks = fs::metadata(&file)
            .ok()
            .filter(|m| m.len() <= 8192)
            .and_then(|_| fs::read(&file).ok())
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        migrar_presets_mv3d(&mut desks);
        let mut studio = Self {
            desks,
            ..Self::default()
        };
        for espacio in shell::EspacioTrabajo::TODOS {
            if !studio.workspace(espacio).valid() {
                studio.reset_workspace(espacio);
            }
        }
        studio
    }
    pub fn save(&self, cache: &Path) -> Result<()> {
        let path = cache.with_file_name("studio-layout-v1.json");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(&self.desks)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
    pub fn workspace(&mut self, espacio: shell::EspacioTrabajo) -> &mut Layout {
        use shell::EspacioTrabajo as E;
        let d = &mut self.desks;
        match espacio {
            E::Montaje => &mut d.assembly,
            E::Edicion => &mut d.edit,
            E::Color => &mut d.color,
            E::Audio => &mut d.audio,
            E::Motion => &mut d.graphics,
            E::Vfx => &mut d.vfx,
            E::TresD => &mut d.tres_d,
            E::Exportacion => &mut d.delivery,
        }
    }
    pub fn page(&mut self, p: Page) -> &mut Layout {
        self.workspace(espacio_de_pagina(p))
    }
    fn reset_workspace(&mut self, espacio: shell::EspacioTrabajo) {
        *self.workspace(espacio) = Layout::preset_workspace(espacio);
        let n = &mut self.generation[espacio.indice()];
        *n = n.wrapping_add(1);
        self.focus = Focus::Desk;
    }
    fn reset(&mut self, p: Page) {
        self.reset_workspace(espacio_de_pagina(p));
    }
    pub fn id_workspace(&self, espacio: shell::EspacioTrabajo) -> egui::Id {
        egui::Id::new((
            "studio-layout",
            espacio.indice() as u8,
            self.generation[espacio.indice()],
        ))
    }
    pub fn id(&self, p: Page) -> egui::Id {
        self.id_workspace(espacio_de_pagina(p))
    }
    fn toggle(&mut self, f: Focus) {
        self.focus = if self.focus == f { Focus::Desk } else { f };
    }
    fn toggle_pair(&mut self, espacio: shell::EspacioTrabajo) {
        self.focus = Focus::Desk;
        let desk = self.workspace(espacio);
        desk.pair = !desk.pair;
    }
    pub fn visible_workspace(&mut self, espacio: shell::EspacioTrabajo) -> Layout {
        let mut l = *self.workspace(espacio);
        if self.focus != Focus::Desk {
            l.library = false;
            l.inspector = false;
            l.pair = false;
        }
        l
    }
    pub fn visible(&mut self, p: Page) -> Layout {
        self.visible_workspace(espacio_de_pagina(p))
    }
}

impl Workspace {
    pub(super) fn studio_keys(&mut self, ctx: &egui::Context) {
        use egui::{Key, Modifiers};
        let suite = &mut self.room.suite;
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::F6) {
            suite.toggle(Focus::Picture);
        } else if self.view.is_some() && key(Key::F7) {
            suite.toggle(Focus::Tracks);
        } else if self.wide_layout && key(Key::F8) {
            suite.toggle_pair(self.room.workspace);
        } else if suite.focus != Focus::Desk && key(Key::Escape) {
            suite.focus = Focus::Desk;
        } else {
            return;
        }
        self.room.source.active = false;
    }
    pub(super) fn studio_views(&mut self, ui: &mut egui::Ui, back: &mut bool) {
        let espacio = self.room.workspace;
        let suite = &mut self.room.suite;
        let was = suite.focus;
        submenu(ui,"Paneles",|ui|{
            ui.set_min_width(206.);
            for (mode,name) in [(Focus::Desk,"Espacio completo     Esc"),(Focus::Picture,"Ampliar visor             F6"),(Focus::Tracks,"Ampliar pistas           F7")]{
                if ui.add_enabled(mode!=Focus::Tracks||self.view.is_some(), egui::Button::new(name).selected(suite.focus==mode).frame(false)).clicked(){
                    suite.focus=mode;ui.close_menu();
                }
            }
            ui.separator();
            let l=suite.workspace(espacio);
            let left=ui.checkbox(&mut l.library,if espacio==shell::EspacioTrabajo::Exportacion{"Salida"}else{"Panel izquierdo"}).changed();
            let right=ui.checkbox(&mut l.inspector,"Inspector").changed();
            if right && l.inspector { l.pair=false; }
            let dual=ui.add_enabled(self.wide_layout,egui::Checkbox::new(&mut l.pair,"Doble visor     F8")).on_hover_text("Origen y Programa juntos si hay espacio y una fuente seleccionada. I y O marcan el origen.").changed();
            ui.separator();
            ui.small("Altura de las pistas");
            ui.horizontal(|ui|{
                for (n,name) in ["Auto","Baja","Alta"].into_iter().enumerate(){
                    ui.selectable_value(&mut l.row,n as u8,name);
                }
            });
            if l.pair && l.inspector{ui.small("El doble visor oculta el inspector si falta espacio.");}
            if left||right||dual{suite.focus=Focus::Desk;}
            ui.separator();
            if ui.button("Guardar distribución").on_hover_text("Recuerda paneles, tamaños y guías de todos los espacios al reiniciar").clicked(){
                match suite.save(&self.cache){
                    Ok(())=>self.room.notice=Some("Distribución guardada en este equipo".into()),
                    Err(e)=>self.room.error=Some(format!("No se pudo guardar la distribución · {e}")),
                }
                ui.close_menu();
            }
            if ui.button("Restablecer este espacio").clicked(){suite.reset_workspace(espacio);ui.close_menu();}
            ui.separator();
            if ui.button("Clásico").clicked(){*back=true;ui.close_menu();}
        });
        if was != suite.focus {
            self.room.source.active = false;
        }
        // «Restaurar» se pinta visible en la barra (desktop_sequence),
        // no escondido en este submenú.
    }

    pub(super) fn ensure_source(&mut self) {
        if self.room.bin.current().is_some() {
            return;
        }
        let Some(v) = &self.view else { return };
        let seq = &v.document.sequence;
        let top = seq
            .tracks
            .iter()
            .rev()
            .filter(|t| t.role == Role::Video)
            .flat_map(|t| &t.items)
            .find(|i| {
                matches!(i.source, Source::Media(_))
                    && (i.timeline.start.ticks..i.timeline.end_exclusive.ticks)
                        .contains(&(self.frame as i64))
            });
        let source = top
            .and_then(|item| match &item.source {
                Source::Media(k) => Some(k),
                _ => None,
            })
            .filter(|k| self.room.bin.name(k).is_some())
            .or_else(|| seq.assets.keys().find(|k| self.room.bin.name(k).is_some()));
        if let Some(k) = source {
            self.room.bin.select(k.clone(), v);
            self.room.source = Default::default();
        }
    }
    pub(super) fn guides_menu(&mut self, ui: &mut egui::Ui) {
        let l = self.room.suite.page(self.room.page);
        // Menú de texto sin caja, en la misma fila que Programa/Origen.
        components::menu_texto(ui, "Guías", 28., |ui| {
            ui.checkbox(&mut l.thirds, "Regla de tercios");
            ui.checkbox(&mut l.safe, "Acción 90 % · títulos 80 %");
            ui.small("Solo en el visor");
            if ui.button("Limpiar guías").clicked() {
                l.safe = false;
                l.thirds = false;
                ui.close_menu();
            }
        });
    }
    pub(super) fn origin(&mut self, ui: &mut egui::Ui, height: f32, busy: bool) {
        let (Some(a), Some(v)) = (self.room.bin.current(), &self.view) else {
            return;
        };
        ui.horizontal(|ui| {
            ui.set_min_height(28.);
            ui.spacing_mut().item_spacing.x = 14.;
            let _ = components::pestana_texto(ui, true, "Origen", 28., 12.5, false);
            ui.add(
                egui::Label::new(RichText::new(&a.name).color(ink::MUTED)).truncate(),
            )
            .on_hover_text(a.name.as_str());
        });
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(rect, 4., ink::CANVAS);
        self.room.source.show(ui, rect, &mut self.room.bin, v, busy);
    }
}

pub(super) fn guides(p: &egui::Painter, r: Rect, layout: Layout) {
    let light = Stroke::new(1., Color32::from_white_alpha(148));
    let dark = Stroke::new(2.5, Color32::from_black_alpha(104));
    for s in [dark, light] {
        if layout.thirds {
            for fraction in [1. / 3., 2. / 3.] {
                p.hline(r.x_range(), r.top() + r.height() * fraction, s);
                p.vline(r.left() + r.width() * fraction, r.y_range(), s);
            }
        }
        if layout.safe {
            for size in [0.9, 0.8] {
                p.rect_stroke(
                    Rect::from_center_size(r.center(), r.size() * size),
                    0.,
                    s,
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}

pub(super) fn drop_target(ui: &egui::Ui, rect: Rect, empty: bool) -> Pos2 {
    let p = ui.painter();
    let center = rect.center();
    if rect.height() < 175. || rect.width() < 290. {
        return center;
    }
    let target = rect.shrink2(Vec2::new(14., 12.));
    let hover = ui.input(|i| !i.raw.hovered_files.is_empty());
    p.rect_filled(
        target,
        10.,
        if hover { ink::ACCENT_SURFACE } else { ink::APP },
    );
    p.rect_stroke(
        target,
        10.,
        Stroke::new(1., if hover { ink::ACCENT } else { ink::BORDER }),
        egui::StrokeKind::Inside,
    );
    let c = center - Vec2::new(0., if rect.height() > 249. { 63. } else { 45. });
    let stroke = Stroke::new(1.6, ink::ACCENT);
    let card = Rect::from_center_size(c, egui::vec2(48., 32.));
    p.rect_stroke(
        card.translate(egui::vec2(-6., -6.)),
        4.,
        Stroke::new(1., ink::MUTED),
        egui::StrokeKind::Inside,
    );
    p.rect_filled(card, 4., ink::FIELD);
    p.rect_stroke(card, 4., stroke, egui::StrokeKind::Inside);
    p.add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-4., -7.),
            c + egui::vec2(-4., 7.),
            c + egui::vec2(7., 0.),
        ],
        ink::ACCENT,
        Stroke::NONE,
    ));
    if rect.height() > 249. {
        let title = if hover {
            "Suelta aquí los archivos"
        } else if empty {
            "Empieza tu montaje"
        } else {
            "Elige la primera toma"
        };
        p.text(
            center - egui::vec2(0., 15.),
            Align2::CENTER_CENTER,
            title,
            FontId::proportional(18.),
            ink::TEXT,
        );
        center + egui::vec2(0., 39.)
    } else {
        center + egui::vec2(0., 14.)
    }
}

// ── Barra superior única ────────────────────────────────────────────
// Una sola fila de 48 px, como las referencias (DaVinci/AE): marca
// compacta a la izquierda, los ocho espacios en texto con un único
// subrayado Signal Blue en el activo (sin cajas, sin iconos, sin
// subtítulos), y a la derecha Importar, Luma/DOUNO en texto y el
// menú Más con el resto de utilidades. Exportación es un espacio
// más, no un botón duplicado. Solo presentación: ningún journal.

/// Alto útil de la fila dentro de los márgenes (48 − 6 − 6).
pub(super) const FILA_RUBROS: f32 = 36.;
/// Alto de los botones de la fila (Importar, utilidades).
pub(super) const FILA_ACCIONES: f32 = 28.;
/// Hueco único entre bloques de la cabecera.
pub(super) const HUECO: f32 = 8.;
/// Alto total de la única barra superior.
pub(super) const CABECERA_ALTO: f32 = 48.;

fn ancho_texto(ui: &egui::Ui, texto: &str, fuente: FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(texto.to_owned(), fuente, ink::TEXT)
        .size()
        .x
}

/// Marca compacta en una línea: «EdiT by MauChrys», sin icono ni
/// segunda línea. El acento vive solo en el subrayado activo.
pub(super) fn brand(ui: &mut egui::Ui) {
    let fuente = crate::desktop_ui::fuente_titulo(ui.ctx(), 15.);
    let ancho_edit = ancho_texto(ui, "EdiT", fuente.clone());
    let ancho = ancho_edit + 6. + ancho_texto(ui, "by MauChrys", FontId::proportional(10.5));
    let (r, respuesta) = ui.allocate_exact_size(Vec2::new(ancho, FILA_RUBROS), Sense::hover());
    respuesta.on_hover_text("EdiT · by MauChrys");
    let p = ui.painter();
    p.text(
        egui::pos2(r.left(), r.center().y),
        Align2::LEFT_CENTER,
        "EdiT",
        fuente,
        ink::TEXT,
    );
    p.text(
        egui::pos2(r.left() + ancho_edit + 6., r.center().y + 1.5),
        Align2::LEFT_CENTER,
        "by MauChrys",
        FontId::proportional(10.5),
        ink::MUTED,
    );
}

/// Navegación de espacios: ocho nombres en texto, ancho según la
/// palabra. El activo va en Paper con subrayado Signal Blue de 2 px
/// bajo el texto; el resto en gris tranquilo. Sin superficies.
pub(super) fn nav(
    ui: &mut egui::Ui,
    actual: shell::EspacioTrabajo,
) -> Option<shell::EspacioTrabajo> {
    let fuente = crate::desktop_ui::fuente_titulo(ui.ctx(), 13.);
    let anchos: Vec<f32> = shell::EspacioTrabajo::TODOS
        .iter()
        .map(|e| ancho_texto(ui, e.nombre(), fuente.clone()) + 20.)
        .collect();
    let total: f32 = anchos.iter().sum::<f32>() + 2. * 7.;
    let (_, tira) = ui.allocate_space(Vec2::new(total, FILA_RUBROS));
    let mut x = tira.left();
    let mut elegida = None;
    for (i, espacio) in shell::EspacioTrabajo::TODOS.iter().enumerate() {
        let rect = Rect::from_min_size(
            egui::pos2(x, tira.top()),
            Vec2::new(anchos[i], FILA_RUBROS),
        );
        x += anchos[i] + 2.;
        let respuesta = ui.interact(rect, egui::Id::new(("edit-espacio-trabajo", i)), Sense::click());
        respuesta.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                *espacio == actual,
                espacio.nombre(),
            )
        });
        if respuesta.clicked() {
            elegida = Some(*espacio);
        }
        let activo = *espacio == actual;
        let color = if !ui.is_enabled() {
            ink::DISABLED
        } else if activo || respuesta.hovered() {
            ink::TEXT
        } else {
            ink::MUTED
        };
        let p = ui.painter();
        p.text(
            rect.center() - Vec2::new(0., 1.),
            Align2::CENTER_CENTER,
            espacio.nombre(),
            fuente.clone(),
            color,
        );
        if activo {
            // Único acento de la barra: subrayado bajo la palabra.
            let texto = anchos[i] - 20.;
            let barra = Rect::from_min_size(
                egui::pos2(rect.center().x - texto / 2., tira.bottom() - 4.),
                Vec2::new(texto, 2.),
            );
            p.rect_filled(barra, 0., ink::ACCENT);
        }
        if respuesta.has_focus() {
            p.rect_stroke(
                rect.shrink(1.),
                2.,
                Stroke::new(1., ink::ACCENT_TEXT),
                egui::StrokeKind::Inside,
            );
        }
        respuesta.on_hover_text(format!(
            "{} · {} · Alt+{}",
            espacio.nombre(),
            espacio.subtitulo(),
            i + 1
        ));
    }
    elegida
}

/// Luma/DOUNO en texto mínimo: «Luma · DOUNO», activo en Paper con
/// el mismo subrayado de acento. Sin pista, pulgar ni puntos.
/// Devuelve `Some(true)` si se eligió Luma, `Some(false)` si DOUNO.
pub(super) fn espacios(ui: &mut egui::Ui, luma: bool) -> Option<bool> {
    let fuente = FontId::proportional(12.);
    let nombres = [
        ("Luma", "Espacio rápido e intuitivo: lo esencial a la vista"),
        (
            "DOUNO",
            "Espacio profesional: parámetros, abstenciones y detalle técnico",
        ),
    ];
    let anchos: Vec<f32> = nombres
        .iter()
        .map(|(nombre, _)| ancho_texto(ui, nombre, fuente.clone()) + 12.)
        .collect();
    let total = anchos[0] + 10. + anchos[1];
    let (_, tira) = ui.allocate_space(Vec2::new(total, FILA_ACCIONES));
    let mut elegida = None;
    let mut x = tira.left();
    for (i, (nombre, ayuda)) in nombres.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            egui::pos2(x, tira.top()),
            Vec2::new(anchos[i], FILA_ACCIONES),
        );
        x += anchos[i] + 10.;
        let respuesta = ui.interact(rect, egui::Id::new(("edit-espacio", i)), Sense::click());
        respuesta.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                ui.is_enabled(),
                (i == 0) == luma,
                nombre,
            )
        });
        if respuesta.clicked() {
            elegida = Some(i == 0);
        }
        let activo = (i == 0) == luma;
        let p = ui.painter();
        p.text(
            rect.center() - Vec2::new(0., 1.),
            Align2::CENTER_CENTER,
            nombre,
            fuente.clone(),
            if activo || respuesta.hovered() {
                ink::TEXT
            } else {
                ink::MUTED
            },
        );
        if activo {
            let texto = anchos[i] - 12.;
            let barra = Rect::from_min_size(
                egui::pos2(rect.center().x - texto / 2., tira.bottom() - 2.),
                Vec2::new(texto, 2.),
            );
            p.rect_filled(barra, 0., ink::ACCENT);
        }
        if respuesta.has_focus() {
            p.rect_stroke(
                rect.shrink(1.),
                2.,
                Stroke::new(1., ink::ACCENT_TEXT),
                egui::StrokeKind::Inside,
            );
        }
        respuesta.on_hover_text(ayuda);
        if i == 0 {
            ui.painter().text(
                egui::pos2(rect.right() + 5., tira.center().y - 1.),
                Align2::CENTER_CENTER,
                "·",
                fuente.clone(),
                ink::DISABLED,
            );
        }
    }
    elegida
}

/// Botón primario de la barra (Importar): el único con caja,
/// Signal Blue con Paper encima, radio 2.
pub(super) fn primario(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(texto).size(12.5).strong().color(ink::PAPER))
            .fill(ink::ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(2.)
            .min_size(Vec2::new(78., FILA_ACCIONES)),
    )
}

/// Botón fantasma pequeño: utilidades que no compiten con la acción.
pub(super) fn fantasma(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(texto).size(12.).color(ink::MUTED))
            .frame(false)
            .min_size(Vec2::new(0., FILA_ACCIONES)),
    )
}

pub(super) fn fantasma_habilitado(
    ui: &mut egui::Ui,
    habilitado: bool,
    texto: &str,
) -> egui::Response {
    ui.add_enabled(
        habilitado,
        egui::Button::new(RichText::new(texto).size(12.).color(ink::MUTED))
            .frame(false)
            .min_size(Vec2::new(0., FILA_ACCIONES)),
    )
}

/// Texto de menú fantasma de la barra (Más): mismo nivel que los
/// botones fantasma para que la fila se lea como un solo grupo.
pub(super) fn texto_fantasma(texto: &str) -> RichText {
    RichText::new(texto).size(12.).color(ink::MUTED)
}

/// Menú con botón fantasma a la altura de la fila (Más).
/// Contenido acotado como todo menú compartido: nunca abarca
/// la pantalla; lo que no cabe se desplaza dentro.
pub(super) fn menu_fantasma<R>(
    ui: &mut egui::Ui,
    texto: &str,
    contenido: impl FnOnce(&mut egui::Ui) -> R,
) {
    egui::menu::menu_custom_button(
        ui,
        egui::Button::new(texto_fantasma(texto))
            .frame(false)
            .min_size(Vec2::new(0., FILA_ACCIONES)),
        |ui| components::menu_acotado(ui, contenido),
    );
}

/// Entrada del menú Más: texto llano sin caja, altura tranquila.
pub(super) fn item_menu(ui: &mut egui::Ui, texto: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(texto).size(12.5).color(ink::TEXT))
            .frame(false)
            .min_size(Vec2::new(0., 24.)),
    )
}

pub(super) fn item_menu_habilitado(
    ui: &mut egui::Ui,
    habilitado: bool,
    texto: &str,
) -> egui::Response {
    ui.add_enabled(
        habilitado,
        egui::Button::new(RichText::new(texto).size(12.5).color(ink::TEXT))
            .frame(false)
            .min_size(Vec2::new(0., 24.)),
    )
}

/// Submenú dentro de Más (Paneles, Atajos): mismo texto que las
/// entradas, sin caja, y acotado como todo menú.
pub(super) fn submenu<R>(
    ui: &mut egui::Ui,
    texto: &str,
    contenido: impl FnOnce(&mut egui::Ui) -> R,
) {
    // Menú contenido: nunca abarca la pantalla (ver
    // components::tamano_max_menu); lo que no cabe se desplaza.
    egui::menu::menu_custom_button(
        ui,
        egui::Button::new(RichText::new(texto).size(12.5).color(ink::TEXT))
            .frame(false)
            .min_size(Vec2::new(0., 24.)),
        |ui| components::menu_acotado(ui, contenido),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn per_task_layout_round_trip_and_repair() {
        let dir = std::env::temp_dir().join(format!("edit-desk-{}", std::process::id()));
        let cache = dir.join("cache");
        let mut s = Suite::default();
        assert!(s.visible(Page::Assembly).pair);
        s.page(Page::Edit).inspector = false;
        s.page(Page::Color).safe = true;
        s.page(Page::Audio).left = 4.;
        s.toggle(Focus::Picture);
        assert!(!s.visible(Page::Edit).library);
        s.save(&cache).unwrap();
        let mut q = Suite::load(&cache);
        assert!(q.visible(Page::Edit).library && !q.visible(Page::Edit).inspector);
        assert!(q.visible(Page::Color).safe && q.visible(Page::Color).inspector);
        assert_eq!(q.visible(Page::Audio), Layout::preset(Page::Audio));
        q.reset(Page::Edit);
        assert!(q.visible(Page::Edit).inspector);
        fs::write(cache.with_file_name("studio-layout-v1.json"), "{?").unwrap();
        assert_eq!(
            Suite::load(&cache).visible(Page::Color),
            Layout::preset(Page::Color)
        );
        // Archivo anterior a Motion/VFX/3D: carga lo guardado y los
        // espacios nuevos entran con su preset, sin perder lo demás.
        let layout = r#"{"library":true,"inspector":true,"pair":false,"thirds":false,"safe":false,"left":0.23,"right":0.26,"top":0.58,"row":0}"#;
        let viejo = format!(
            r#"{{"assembly":{layout},"edit":{layout},"color":{layout},"audio":{layout},"graphics":{layout},"delivery":{layout}}}"#
        );
        fs::write(cache.with_file_name("studio-layout-v1.json"), viejo).unwrap();
        let mut cargada = Suite::load(&cache);
        assert_eq!(cargada.workspace(shell::EspacioTrabajo::Edicion).left, 0.23);
        assert_eq!(
            *cargada.workspace(shell::EspacioTrabajo::Vfx),
            Layout::preset_workspace(shell::EspacioTrabajo::Vfx)
        );
        assert_eq!(
            *cargada.workspace(shell::EspacioTrabajo::TresD),
            Layout::preset_workspace(shell::EspacioTrabajo::TresD)
        );
        // Presets viejos exactos de Motion/VFX/3D migran al lienzo
        // protagonista; un ajuste propio (VFX arrastrado) se respeta.
        let viejo = |l: f32, r: f32, t: f32, row: u8| {
            format!(
                r#"{{"library":true,"inspector":true,"pair":false,"thirds":false,"safe":false,"left":{l},"right":{r},"top":{t},"row":{row}}}"#
            )
        };
        let archivo = format!(
            r#"{{"assembly":{layout},"edit":{layout},"color":{layout},"audio":{layout},"graphics":{},"delivery":{layout},"vfx":{},"tres_d":{}}}"#,
            viejo(0.23, 0.30, 0.62, 1),
            viejo(0.31, 0.28, 0.56, 0),
            viejo(0.21, 0.27, 0.66, 1),
        );
        fs::write(cache.with_file_name("studio-layout-v1.json"), archivo).unwrap();
        let mut migrada = Suite::load(&cache);
        assert_eq!(
            *migrada.workspace(shell::EspacioTrabajo::Motion),
            Layout::preset_workspace(shell::EspacioTrabajo::Motion)
        );
        assert!(!migrada.workspace(shell::EspacioTrabajo::Motion).library);
        assert_eq!(migrada.workspace(shell::EspacioTrabajo::Vfx).left, 0.31);
        assert_eq!(
            *migrada.workspace(shell::EspacioTrabajo::TresD),
            Layout::preset_workspace(shell::EspacioTrabajo::TresD)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[test]
    fn cabecera_ocho_espacios_en_orden() {
        let titulos: Vec<_> = shell::EspacioTrabajo::TODOS
            .iter()
            .map(|e| e.nombre())
            .collect();
        assert_eq!(
            titulos,
            ["Montaje", "Edición", "Color", "Audio", "Motion", "VFX", "3D", "Exportación"]
        );
        for espacio in shell::EspacioTrabajo::TODOS {
            assert!(!espacio.subtitulo().is_empty());
        }
        // Motion/VFX/3D recuerdan distribución propia, distinta de
        // Gráficos heredado (Motion) y entre sí.
        let mut suite = Suite::default();
        suite.workspace(shell::EspacioTrabajo::Vfx).left = 0.31;
        assert_eq!(suite.workspace(shell::EspacioTrabajo::Vfx).left, 0.31);
        assert_ne!(
            suite.workspace(shell::EspacioTrabajo::Motion).left,
            0.31
        );
        assert_ne!(
            Layout::preset_workspace(shell::EspacioTrabajo::TresD),
            Layout::preset_workspace(shell::EspacioTrabajo::Motion)
        );
    }

    #[test]
    fn cabecera_una_sola_fila_de_48() {
        // Una barra, no dos: 48 px con márgenes 6+6 y botones de 28.
        assert_eq!(CABECERA_ALTO, 48.);
        assert_eq!(FILA_RUBROS + 12., CABECERA_ALTO);
        assert!(FILA_ACCIONES <= FILA_RUBROS);
    }

    #[test]
    fn cabecera_clic_segmented_y_rubro() {
        let ctx = egui::Context::default();
        crate::desktop_ui::apply(&ctx);
        let mut luma = true;
        let mut espacio = shell::EspacioTrabajo::Edicion;
        let mut draw = |events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1600., 900.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if let Some(e) = espacios(ui, luma) {
                            luma = e;
                        }
                        if let Some(e) = nav(ui, espacio) {
                            espacio = e;
                        }
                    });
                },
            )
        };
        let salida = draw(vec![]);
        let punto = |label: &str| {
            salida
                .shapes
                .iter()
                .find_map(|c| match &c.shape {
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("sin {label}"))
        };
        for (label, _) in [("DOUNO", ()), ("VFX", ())] {
            let pos = punto(label);
            for pressed in [true, false] {
                draw(vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
            }
        }
        assert!(!luma);
        assert!(espacio == shell::EspacioTrabajo::Vfx);
    }
}
