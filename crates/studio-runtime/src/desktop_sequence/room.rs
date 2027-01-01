//! Desktop workspaces use the same document, selection, undo log and monitor.
use super::*;
use crate::desktop_contextual::Section;
use picker::Pick;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Page {
    Assembly,
    #[default]
    Edit,
    Color,
    Audio,
    Graphics,
    Delivery,
}
#[derive(Default)]
pub(super) struct Room {
    pub bin: library::Library,
    pub suite: suite::Suite,
    pub review: review::Review,
    pub inbox: Option<review_file::Inbox>,
    pub trial: super::trial::Trial,
    pub marquee: timeline::Marquee,
    pub page: Page,
    /// Espacio del shell (Montaje…Exportación). La página es la
    /// superficie-motor; el espacio es el arreglo espacial y la
    /// navegación. Cambiarlo no toca proyecto, selección ni journal.
    pub workspace: shell::EspacioTrabajo,
    pub pane: u8,
    pub notice: Option<String>,
    pub error: Option<String>,
    pub pending: Option<String>,
    pub fit: bool,
    pub nav: viewport::Navigation,
    pub assume: bool,
    pub only_bin: bool,
    pub player: Option<transport::Player>,
    pub projects: Option<Vec<PathBuf>>,
    pub silent: bool,
    pub source: source::SourceMonitor,
}

impl Workspace {
    pub(super) fn new_project(&mut self, ctx: &egui::Context, profile: &'static str) {
        let root = self.cache.with_file_name("Proyectos");
        self.task(ctx, move |r| {
            std::fs::create_dir_all(&root)?;
            let t = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
            let path = root.join(format!("Montaje-{t}.edit"));
            r.check()?;
            commands::create(&path, profile)?;
            Ok(Done::Open(
                path.canonicalize()?,
                commands::view(&path)?,
                Ok(None),
            ))
        });
    }
    fn choose_project(&mut self, ctx: &egui::Context, mut path: PathBuf) {
        if path
            .file_name()
            .is_some_and(|p| p.eq_ignore_ascii_case("baseline.json"))
        {
            path.pop();
        }
        if path.is_dir() {
            self.journal = path.to_string_lossy().into_owned();
            self.open(ctx, false);
        } else if path.is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            let t = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            self.source = path.to_string_lossy().into_owned();
            self.v2 = path
                .with_extension(format!("{t}.v2.json"))
                .to_string_lossy()
                .into_owned();
            self.journal = path
                .with_extension(format!("{t}.journal"))
                .to_string_lossy()
                .into_owned();
            self.open(ctx, true);
        } else {
            self.room.error = Some(
                "Elige la carpeta de montaje, baseline.json o un proyecto .studio.json".into(),
            );
        }
    }
    pub(crate) fn receive(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        if files.is_empty() {
            return;
        }
        self.room.suite.focus = suite::Focus::Desk;
        self.room.suite.page(self.room.page).library = true;
        if files.len() == 1 && !supported_media_path(&files[0]) {
            let path = files[0].clone();
            if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("editmarks"))
            {
                self.receive_notes(&path);
                return;
            }
            if path.extension().is_some_and(|x| {
                x.eq_ignore_ascii_case("srt")
                    || x.eq_ignore_ascii_case("vtt")
                    || x.eq_ignore_ascii_case("ttml")
                    || x.eq_ignore_ascii_case("dfxp")
            }) {
                self.load_srt(ctx, path);
            } else if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("otio"))
            {
                self.panel.reference = Some(path.clone());
                self.ot_path = path.to_string_lossy().into_owned();
                self.panel.report.clear();
                self.room.pane = 2;
            } else {
                self.choose_project(ctx, path);
            }
            return;
        }
        if let Some(p) = files
            .iter()
            .find(|p| !supported_media_path(p) || !p.is_file())
        {
            self.room.error = Some(format!(
                "Archivo inaccesible o formato no admitido · {}",
                p.display()
            ));
            return;
        }
        if !stage_media(&mut self.panel.desk.queue, files) {
            self.room.error = Some("Admite hasta 32 archivos por lote.".into());
            return;
        }
        self.room.assume = false;
        self.room.pane = 0;
        if self.room.page == Page::Delivery {
            self.workspace(Page::Edit);
            self.room.suite.page(Page::Edit).library = true;
        }
        self.panel.desk.ingest = true;
        if self.view.is_none() {
            self.new_project(ctx, "16:9");
        }
    }
    fn load_srt(&mut self, ctx: &egui::Context, path: PathBuf) {
        let read = || -> Result<Vec<studio::studio_tools::Cue>> {
            let v = self
                .view
                .as_ref()
                .ok_or("Abre el montaje antes de añadir subtítulos")?;
            if !path.is_file() || path.metadata()?.len() > 1048576 {
                return Err("Elige un SRT, VTT o TTML de hasta 1 MB".into());
            }
            // SRT, WebVTT y TTML por el modelo completo; el panel heredado
            // recibe fotogramas y texto plano (pérdida declarada en
            // subtitles::to_legacy).
            let doc = studio::subtitles::parse_auto(&std::fs::read_to_string(&path)?)?;
            studio::subtitles::to_legacy(&doc.cues, v.document.sequence.profile.fps)
        };
        match read() {
            Ok(c) => {
                self.panel.desk.invalidate();
                self.panel.cues = c;
                self.panel.page = 0;
                self.panel.shift = 0;
                self.room.pane = 2;
                self.status =
                    "Subtítulos guardados en el montaje · abre Subtítulos para revisar los textos"
                        .into();
                self.journalar_mezcla_cues(ctx);
            }
            Err(e) => self.room.error = Some(e.to_string()),
        }
    }
    pub(super) fn browse(&mut self, ctx: &egui::Context, kind: Pick) {
        self.room.player = None;
        match picker::choose(kind) {
            Ok(files) if files.is_empty() => {}
            Ok(files) if kind == Pick::Output => {
                self.output = files[0].to_string_lossy().into_owned()
            }
            Ok(files) => self.receive(ctx, files),
            Err(e) => self.room.error = Some(e.to_string()),
        }
    }
    /// Cambia de espacio del shell: mismo proyecto, selección,
    /// cursor, formularios e historial. Solo cambian la página-motor
    /// que se pinta, el panel izquierdo, la pestaña del inspector y
    /// la distribución recordada de ese espacio. Si no hay selección,
    /// se propone el clip bajo el cursor (comportamiento previo);
    /// una selección existente jamás se sustituye al navegar.
    pub(super) fn ir_a_espacio(&mut self, espacio: shell::EspacioTrabajo) {
        use shell::EspacioTrabajo as E;
        self.room.workspace = espacio;
        let (pagina, pane, tab) = match espacio {
            E::Montaje => (Page::Assembly, 0, Section::Edit),
            E::Edicion => (Page::Edit, 0, Section::Edit),
            E::Color => (Page::Color, 3, Section::Color),
            E::Audio => (Page::Audio, 0, Section::Audio),
            // Motion: títulos y animación sobre la página de gráficos.
            E::Motion => (Page::Graphics, 0, Section::Graphics),
            // VFX: biblioteca de efectos + inspector de movimiento/
            // efectos sobre la edición; máscara a un clic en su pestaña.
            E::Vfx => (Page::Graphics, 4, Section::Motion),
            // 3D: escena y cámara sobre gráficos, con su viewport abierto.
            E::TresD => (Page::Graphics, 0, Section::Motion),
            E::Exportacion => (Page::Delivery, 0, Section::Edit),
        };
        if espacio == E::TresD {
            self.escena3d.abierto = true;
        }
        match espacio {
            E::Motion => self.ws_mv3d.fijar_dominio(studio::superficie_motion_vfx_3d::DominioWs::Motion),
            E::Vfx => self.ws_mv3d.fijar_dominio(studio::superficie_motion_vfx_3d::DominioWs::Vfx),
            E::TresD => self.ws_mv3d.fijar_dominio(studio::superficie_motion_vfx_3d::DominioWs::TresD),
            _ => {}
        }
        self.entrar(pagina, pane, tab);
    }
    pub(super) fn workspace(&mut self, p: Page) {
        // Las rutas internas por página sincronizan el espacio; entrar
        // a Gráficos desde 3D no te devuelve a Motion.
        self.room.workspace = match p {
            Page::Graphics if self.room.workspace == shell::EspacioTrabajo::TresD => {
                shell::EspacioTrabajo::TresD
            }
            _ => suite::espacio_de_pagina(p),
        };
        let pane = if p == Page::Color { 3 } else { 0 };
        let tab = match p {
            Page::Graphics => Section::Graphics,
            Page::Color => Section::Color,
            Page::Audio => Section::Audio,
            _ => Section::Edit,
        };
        self.entrar(p, pane, tab);
    }
    fn entrar(&mut self, p: Page, pane: u8, tab: Section) {
        if p == Page::Color && self.room.page != Page::Color {
            self.scopes.begin_grading();
        }
        self.room.suite.focus = suite::Focus::Desk;
        if p == Page::Delivery {
            self.room.suite.workspace(self.room.workspace).library = true;
        }
        self.room.page = p;
        self.room.source.active = false;
        self.room.pane = pane;
        self.inspector_tab = tab;
        if matches!(p, Page::Graphics | Page::Color | Page::Edit) && self.selection.is_none() {
            if let Some(v) = &self.view {
                let id = v
                    .document
                    .sequence
                    .tracks
                    .iter()
                    .rev()
                    .filter(|t| t.role == Role::Video)
                    .flat_map(|t| &t.items)
                    .find(|i| {
                        (i.timeline.start.ticks..i.timeline.end_exclusive.ticks)
                            .contains(&(self.frame as i64))
                    })
                    .map(|i| i.id.clone());
                if let Some(id) = id {
                    self.select(id);
                }
            }
        }
    }
    /// Izquierda de la única barra: marca compacta y los ocho
    /// espacios en texto. El resto de la fila lo ocupa el grupo de
    /// la derecha (Importar, Luma/DOUNO, Más).
    pub(super) fn menu(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        suite::brand(ui);
        ui.add_space(16.);
        if let Some(espacio) = suite::nav(ui, self.room.workspace) {
            if espacio != self.room.workspace {
                self.ir_a_espacio(espacio);
            }
        }
    }
    /// Importar, pequeño y primario, a la derecha de la barra.
    pub(super) fn importar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if suite::primario(ui, "Importar")
            .on_hover_text("Ctrl+I · Video, audio o imágenes")
            .clicked()
        {
            self.browse(ctx, Pick::Import);
        }
    }
    /// Nuevo y Abrir viven en el menú Más, no en la barra.
    pub(super) fn acciones_proyecto(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.menu_button("Nuevo", |ui| {
            for (name, key) in [
                ("Horizontal · 1080p", "16:9"),
                ("Vertical · 1080p", "9:16"),
                ("Cuadrado · 1080", "1:1"),
                ("Horizontal · 720p", "720p"),
                ("Horizontal · 4K", "4k"),
            ] {
                if ui.button(name).clicked() {
                    self.new_project(ctx, key);
                    ui.close_menu();
                }
            }
        });
        if suite::item_menu(ui, "Abrir")
            .on_hover_text("Ctrl+O · Selecciona baseline.json o un proyecto .studio.json")
            .clicked()
        {
            ui.close_menu();
            self.browse(ctx, Pick::Project);
        }
    }
    pub(super) fn pending_files(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.panel.desk.queue.is_empty() {
            return;
        }
        ui.label(format!("Pendientes · {}", self.panel.desk.queue.len()));
        if let Some(reason) = &self.room.error {
            ui.colored_label(Color32::LIGHT_RED, reason);
        }
        let mut remove = None;
        for (i, p) in self.panel.desk.queue.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Quitar del lote")
                    .clicked()
                {
                    remove = Some(i);
                }
                ui.add(
                    egui::Label::new(p.file_name().unwrap_or_default().to_string_lossy())
                        .truncate(),
                )
                .on_hover_text(p.to_string_lossy());
            });
        }
        if let Some(i) = remove {
            self.panel.desk.queue.remove(i);
            self.room.error = None;
            self.room.assume = false;
        }
        if self.panel.desk.queue.is_empty() {
            return;
        }
        if self
            .room
            .error
            .as_ref()
            .is_some_and(|e| e.contains(studio::media_ingestion::COLOR_CHOICE))
            && self
                .view
                .as_ref()
                .is_some_and(|v| v.document.native_start())
        {
            ui.label(
                "Confirma solo si todos los videos sin etiquetas de este lote son SDR Rec.709.",
            );
            if components::action(ui, true, "Confirmar Rec.709", true).clicked() {
                self.room.assume = true;
                self.panel.desk.ingest = true;
            }
        }
        ui.horizontal(|ui| {
            if ui.button("Reintentar").clicked() {
                self.panel.desk.ingest = true;
                if self.view.is_none() {
                    self.new_project(ctx, "16:9");
                }
            }
            if ui.button("Vaciar").clicked() {
                self.panel.desk.queue.clear();
                self.panel.desk.ingest = false;
                self.room.error = None;
                self.room.assume = false;
            }
        });
        ui.separator();
    }
    fn recent(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.room.projects.is_none() {
            let mut paths = std::fs::read_dir(self.cache.with_file_name("Proyectos"))
                .into_iter()
                .flatten()
                .filter_map(|entry| entry.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().is_some_and(|s| s == "edit") && p.join("baseline.json").is_file()
                })
                .collect::<Vec<_>>();
            paths.sort_unstable_by(|a, b| b.cmp(a));
            paths.truncate(6);
            self.room.projects = Some(paths);
        }
        let mut open = None;
        if let Some(paths) = &self.room.projects {
            if !paths.is_empty() {
                ui.separator();
                ui.small("Montajes recientes");
            }
            for path in paths {
                if ui
                    .button(path.file_stem().unwrap_or_default().to_string_lossy())
                    .on_hover_text(path.to_string_lossy())
                    .clicked()
                {
                    open = Some(path.clone());
                }
            }
        }
        if let Some(path) = open {
            self.choose_project(ctx, path);
        }
    }
    pub(super) fn import_options(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        if self.opened.is_none() {
            self.recent(ui, ctx);
        }
        if self.opened.is_none()
            && PathBuf::from("demo/production.studio.json").is_file()
            && ui.button("Abrir demo").clicked()
        {
            self.choose_project(ctx, PathBuf::from("demo/production.studio.json"));
        }
        ui.collapsing("Opciones de importación", |ui| {
            ui.checkbox(&mut self.room.only_bin, "Solo en la bandeja")
                .on_hover_text(
                    "Desactiva la colocación automática del primer clip en una secuencia vacía",
                );
            if self.panel.desk.still == 0 {
                self.panel.desk.still = 90;
            }
            ui.add(
                egui::DragValue::new(&mut self.panel.desk.still)
                    .range(1..=1800)
                    .prefix("Fotos · ")
                    .suffix(" cuadros"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut self.media_path_input)
                    .hint_text("Ruta del archivo"),
            );
            if ui.button("Importar ruta").clicked() {
                let p = PathBuf::from(self.media_path_input.trim().trim_matches('"'));
                self.receive(ctx, vec![p]);
            }
        });
    }
    pub(super) fn select_placed(&mut self, id: String) {
        let Some(v) = &self.view else { return };
        if let Some(i) = v
            .document
            .sequence
            .tracks
            .iter()
            .flat_map(|t| &t.items)
            .find(|i| i.id == id)
        {
            self.frame = i.timeline.start.ticks as u64;
            if let Source::Media(k) = &i.source {
                self.room.bin.select(k.clone(), v);
            }
            self.select(id.clone());
            if self.selection.is_none() {
                self.select_aux(id);
            }
            self.room.fit = true;
            self.room.source.active = false;
        }
    }
    pub(super) fn install_batch(&mut self, ctx: &egui::Context, b: studio::cut_room::Imported) {
        self.panel.desk.queue.clear();
        self.set_view(b.view);
        if let (Some(id), Some(v)) = (b.sources.first(), self.view.as_ref()) {
            self.room.bin.select(id.clone(), v);
        }
        if let Some(id) = b.first {
            self.select_placed(id);
        }
        self.room.error = b.notice;
        self.room.notice = Some(match b.sources.len() {
            0 => "Esos medios ya están en el proyecto.".into(),
            1 => "Una fuente nueva".into(),
            n => format!("{n} fuentes nuevas"),
        });
        self.request(ctx);
    }
    /// Pie mínimo: estado a la izquierda; a la derecha, en gris
    /// pequeño, proyecto y formato. La ruta completa no se pinta:
    /// vive en el hover del nombre y un clic la copia.
    pub(super) fn bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            // Derecha primero para reservar su ancho; el estado se
            // queda con el resto y se trunca sin empujar.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.;
                if let Some(v) = &self.view {
                    let p = &v.document.sequence.profile;
                    ui.small(
                        RichText::new(format!(
                            "{} × {} · {:.2} fps · Rev. {}",
                            p.width,
                            p.height,
                            p.fps.num as f64 / p.fps.den as f64,
                            v.status.revision
                        ))
                        .color(crate::desktop_ui::tokens::MUTED),
                    );
                }
                if let Some(path) = &self.opened {
                    let nombre = path.file_stem().unwrap_or_default().to_string_lossy();
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(nombre.as_ref())
                                    .size(11.)
                                    .color(crate::desktop_ui::tokens::MUTED),
                            )
                            .frame(false),
                        )
                        .on_hover_text(format!("{}\nClic para copiar la ruta", path.display()))
                        .clicked()
                    {
                        ui.ctx().copy_text(path.to_string_lossy().into_owned());
                    }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    if let Some(e) = self.room.error.clone() {
                        if ui.small_button("×").clicked() {
                            self.room.error = None;
                        }
                        ui.add(
                            egui::Label::new(RichText::new(&e).color(Color32::LIGHT_RED))
                                .truncate(),
                        )
                        .on_hover_text(e);
                    } else if let Some(text) = self.room.notice.clone() {
                        if ui.small_button("×").clicked() {
                            self.room.notice = None;
                        }
                        ui.add(
                            egui::Label::new(
                                RichText::new(&text)
                                    .color(crate::desktop_ui::tokens::ACCENT_TEXT),
                            )
                            .truncate(),
                        )
                        .on_hover_text(text);
                    } else {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.status)
                                    .size(11.5)
                                    .color(crate::desktop_ui::tokens::MUTED),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.status);
                    }
                });
            });
        });
    }
}
