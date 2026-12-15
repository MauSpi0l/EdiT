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
    fn preset(page: Page) -> Self {
        Self {
            library: true,
            inspector: page != Page::Assembly,
            pair: page == Page::Assembly,
            thirds: false,
            safe: false,
            left: match page {
                Page::Assembly => 0.249,
                Page::Color => 0.245,
                _ => 0.23,
            },
            right: match page {
                Page::Audio | Page::Color | Page::Graphics => 0.29,
                _ => 0.26,
            },
            top: match page {
                Page::Audio => 0.48,
                Page::Color | Page::Graphics => 0.64,
                _ => 0.58,
            },
            row: 0,
        }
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
                ((available - 36.) / n.max(1) as f32).clamp(34., if enlarged { 105. } else { 65. })
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Desks {
    assembly: Layout,
    edit: Layout,
    color: Layout,
    audio: Layout,
    graphics: Layout,
    delivery: Layout,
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
        }
    }
}

#[derive(Default)]
pub(super) struct Suite {
    desks: Desks,
    pub focus: Focus,
    generation: [u32; 6],
    pub dual_now: bool,
}
impl Suite {
    pub fn load(cache: &Path) -> Self {
        let file = cache.with_file_name("studio-layout-v1.json");
        let desks = fs::metadata(&file)
            .ok()
            .filter(|m| m.len() <= 8192)
            .and_then(|_| fs::read(&file).ok())
            .and_then(|s| serde_json::from_slice(&s).ok())
            .unwrap_or_default();
        let mut studio = Self {
            desks,
            ..Self::default()
        };
        for page in [
            Page::Assembly,
            Page::Edit,
            Page::Color,
            Page::Audio,
            Page::Graphics,
            Page::Delivery,
        ] {
            if !studio.page(page).valid() {
                studio.reset(page);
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
    pub fn page(&mut self, p: Page) -> &mut Layout {
        let d = &mut self.desks;
        match p {
            Page::Assembly => &mut d.assembly,
            Page::Edit => &mut d.edit,
            Page::Color => &mut d.color,
            Page::Audio => &mut d.audio,
            Page::Graphics => &mut d.graphics,
            Page::Delivery => &mut d.delivery,
        }
    }
    fn reset(&mut self, p: Page) {
        *self.page(p) = Layout::preset(p);
        let n = &mut self.generation[p as usize];
        *n = n.wrapping_add(1);
        self.focus = Focus::Desk;
    }
    pub fn id(&self, p: Page) -> egui::Id {
        egui::Id::new(("studio-layout", p as u8, self.generation[p as usize]))
    }
    fn toggle(&mut self, f: Focus) {
        self.focus = if self.focus == f { Focus::Desk } else { f };
    }
    fn toggle_pair(&mut self, p: Page) {
        self.focus = Focus::Desk;
        let desk = self.page(p);
        desk.pair = !desk.pair;
    }
    pub fn visible(&mut self, p: Page) -> Layout {
        let mut l = *self.page(p);
        if self.focus != Focus::Desk {
            l.library = false;
            l.inspector = false;
            l.pair = false;
        }
        l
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
            suite.toggle_pair(self.room.page);
        } else if suite.focus != Focus::Desk && key(Key::Escape) {
            suite.focus = Focus::Desk;
        } else {
            return;
        }
        self.room.source.active = false;
    }
    pub(super) fn studio_views(&mut self, ui: &mut egui::Ui, back: &mut bool) {
        let page = self.room.page;
        let suite = &mut self.room.suite;
        let was = suite.focus;
        ui.menu_button("Paneles",|ui|{
            ui.set_min_width(206.);
            for (mode,name) in [(Focus::Desk,"Espacio completo     Esc"),(Focus::Picture,"Ampliar visor             F6"),(Focus::Tracks,"Ampliar pistas           F7")]{
                if ui.add_enabled(mode!=Focus::Tracks||self.view.is_some(), egui::Button::new(name).selected(suite.focus==mode).frame(false)).clicked(){
                    suite.focus=mode;ui.close_menu();
                }
            }
            ui.separator();
            let l=suite.page(page);
            let left=ui.checkbox(&mut l.library,if page==Page::Delivery{"Salida"}else{"Panel izquierdo"}).changed();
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
            if ui.button("Restablecer este espacio").clicked(){suite.reset(page);ui.close_menu();}
            ui.separator();
            if ui.button("Clásico").clicked(){*back=true;ui.close_menu();}
        });
        if was != suite.focus {
            self.room.source.active = false;
        }
        if suite.focus != Focus::Desk && ui.button("Restaurar").on_hover_text("Esc").clicked() {
            suite.focus = Focus::Desk;
        }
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
        ui.menu_button("Guías", |ui| {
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
            ui.set_min_height(23.);
            ui.label(RichText::new("Origen").strong().color(ink::ACCENT));
            ui.separator();
            ui.add(egui::Label::new(&a.name).truncate())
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

pub(super) fn brand(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(24., 24.), Sense::hover());
    for (i, length) in [20., 13., 18.].into_iter().enumerate() {
        let start = r.min + Vec2::new(1., 3. + 7. * i as f32);
        let a = Vec2::new(length, 0.);
        let b = Vec2::new(-2., 4.);
        ui.painter().add(egui::Shape::convex_polygon(
            vec![start, start + a, start + a + b, start + b],
            ink::ACCENT,
            Stroke::NONE,
        ));
    }
    ui.label(RichText::new("EdiT").size(20.).strong().color(ink::TEXT));
    if ui.ctx().screen_rect().width() >= 1200. {
        ui.label(RichText::new("STUDIO").size(10.).color(ink::ACCENT))
            .on_hover_text("EdiT Studio · BY MAUCHRYS");
    }
}

fn icon(p: &egui::Painter, c: Pos2, page: Page, ink: Color32) {
    let s = Stroke::new(1.55, ink);
    let line = |x, y, u, v| {
        p.line_segment([c + Vec2::new(x, y), c + Vec2::new(u, v)], s);
    };
    match page {
        Page::Assembly => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::new(16., 13.)),
                2.,
                s,
                egui::StrokeKind::Inside,
            );
            for y in [-3.2, 3.2] {
                line(-7., y, 7., y);
            }
            for x in [-4., 0., 4.] {
                line(x, -5.5, x, -3.);
                line(x, 3., x, 5.5);
            }
        }
        Page::Edit => {
            for a in [-1., 1.] {
                p.circle_stroke(c + Vec2::new(-5., 4.5 * a), 2.4, s);
                line(-3., 3. * a, 6., -5.5 * a);
            }
        }
        Page::Color => {
            for (x, y) in [(0., -3.3), (-3.4, 2.9), (3.4, 2.9)] {
                p.circle_stroke(c + Vec2::new(x, y), 4., s);
            }
        }
        Page::Audio => {
            for (i, y) in [2., 5., 8., 3.5, 6., 2.].into_iter().enumerate() {
                let x = -7.5 + 3. * i as f32;
                line(x, -y, x, y);
            }
        }
        Page::Graphics => {
            line(-6., -6., 6., -6.);
            line(0., -6., 0., 6.);
            line(-3., 6., 3., 6.);
            for x in [-6., 6.] {
                line(x, -6., x, -3.);
            }
        }
        Page::Delivery => {}
    }
}

pub(super) fn tab(ui: &mut egui::Ui, page: Page, title: &str, active: bool) -> egui::Response {
    if ui.ctx().screen_rect().width() < 1100. {
        return ui.selectable_label(active, title);
    }
    let f = FontId::proportional(13.);
    let w = ui
        .painter()
        .layout_no_wrap(title.into(), f.clone(), ink::TEXT)
        .size()
        .x
        + 40.;
    let (r, response) = ui.allocate_exact_size(Vec2::new(w, 34.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            title,
        )
    });
    let p = ui.painter();
    let color = if active {
        ink::ACCENT
    } else if response.hovered() {
        ink::TEXT
    } else {
        Color32::from_rgb(183, 191, 205)
    };
    if active || response.hovered() {
        p.rect_filled(r, 4., if active { ink::PANEL } else { ink::HOVER });
    }
    if active {
        p.hline(
            (r.left() + 5.)..=(r.right() - 5.),
            r.bottom() - 1.,
            Stroke::new(2., color),
        );
    }
    icon(p, egui::pos2(r.left() + 16., r.center().y), page, color);
    p.text(
        egui::pos2(r.left() + 30., r.center().y),
        Align2::LEFT_CENTER,
        title,
        f,
        color,
    );
    response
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
        fs::remove_dir_all(dir).unwrap();
    }
}
