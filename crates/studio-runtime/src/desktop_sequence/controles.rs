//! Ventana nativa de controles Luma/DOUNO (sin JSON manual):
//! Montaje · Sonido · Relieve y 3D · Efectos · Buscar.
//! El estado y las cotas viven en `studio::controles_nativos`;
//! aquí solo se pinta y se devuelve la solicitud del journal.
use super::*;
use std::path::Path;
use studio::controles_nativos::{
    ControlEdl, ControlGenAudio, ControlPaleta, ControlPerspectivaPlana, ControlPluginWasm,
    ControlRelieveWeb, ControlSplats, DestinoControl, DominioSonido, GRUPOS_MENU, VistaEdl,
};
use studio::superficie_splats::PiezaSplats;

#[derive(Default)]
pub(super) struct Panel {
    pub abierto: bool,
    grupo: usize,
    edl: ControlEdl,
    vista_edl: Option<VistaEdl>,
    sonido: ControlGenAudio,
    destino_wav: String,
    relieve: ControlRelieveWeb,
    splats: Option<ControlSplats>,
    foto_ppm: String,
    perspectiva: ControlPerspectivaPlana,
    plugin: ControlPluginWasm,
    pub(super) paleta: ControlPaleta,
    resultados: Vec<studio::paleta::ResultadoPaleta>,
    estado: String,
    contador: u64,
}

impl Panel {
    /// Abre Controles en Relieve y 3D (splats desde foto, relieve
    /// web): lo usa el espacio 3D para crear la reconstrucción sin
    /// duplicar su formulario.
    pub(super) fn abrir_relieve(&mut self) {
        self.abierto = true;
        self.grupo = 2;
    }

    /// Abre Controles en Efectos (perspectiva nodal y plugin WASM
    /// aislado): lo usa el espacio VFX para probar el plugin.
    pub(super) fn abrir_efectos(&mut self) {
        self.abierto = true;
        self.grupo = 3;
    }

    fn id(&mut self, prefijo: &str) -> String {
        self.contador += 1;
        format!("{prefijo}:{}", self.contador)
    }

    /// Pinta la ventana; devuelve la solicitud a aplicar al
    /// journal (una edición deshacible) si la persona aprueba.
    pub(super) fn mostrar(
        &mut self,
        ctx: &egui::Context,
        journal: Option<&PathBuf>,
        revision: Option<u64>,
        cuadro: u64,
    ) -> Option<Request> {
        if !self.abierto {
            return None;
        }
        let mut solicitud = None;
        let mut abierto = self.abierto;
        egui::Window::new("Controles")
            .open(&mut abierto)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (i, grupo) in GRUPOS_MENU.iter().enumerate() {
                        if ui.selectable_label(self.grupo == i, *grupo).clicked() {
                            self.grupo = i;
                        }
                    }
                });
                ui.separator();
                match self.grupo {
                    0 => self.grupo_montaje(ui, journal, &mut solicitud),
                    1 => self.grupo_sonido(ui, journal),
                    2 => self.grupo_relieve(ui, revision, cuadro, &mut solicitud),
                    3 => self.grupo_efectos(ui),
                    _ => self.grupo_buscar(ui, journal),
                }
                if !self.estado.is_empty() {
                    ui.separator();
                    ui.label(&self.estado);
                }
            });
        self.abierto = abierto;
        solicitud
    }

    fn grupo_montaje(
        &mut self,
        ui: &mut egui::Ui,
        journal: Option<&PathBuf>,
        solicitud: &mut Option<Request>,
    ) {
        ui.heading("Importar montaje EDL");
        ui.horizontal(|ui| {
            ui.label("Archivo EDL");
            ui.text_edit_singleline(&mut self.edl.archivo);
        });
        ui.add(egui::Slider::new(&mut self.edl.en_cuadro, 0..=54000).text("Entra en el cuadro"));
        ui.horizontal(|ui| {
            ui.label("Cuadros por segundo");
            for (num, den, nombre) in [
                (24, 1, "24"),
                (25, 1, "25"),
                (30, 1, "30"),
                (50, 1, "50"),
                (60, 1, "60"),
                (24000, 1001, "23,976"),
                (30000, 1001, "29,97"),
            ] {
                if ui
                    .selectable_label(self.edl.fps_num == num && self.edl.fps_den == den, nombre)
                    .clicked()
                {
                    self.edl.fps_num = num;
                    self.edl.fps_den = den;
                }
            }
        });
        ui.checkbox(
            &mut self.edl.aceptar_perdidas,
            "Acepto lo que no entra (tras ver el informe)",
        );
        if ui
            .add_enabled(
                journal.is_some(),
                egui::Button::new("Ver informe de fidelidad"),
            )
            .clicked()
        {
            match journal.map(|j| self.edl.preparar(j)) {
                Some(Ok(vista)) => {
                    self.estado = format!(
                        "{} eventos, {} operaciones{}",
                        vista.eventos,
                        vista.operaciones,
                        if vista.sin_perdida {
                            ", sin pérdida"
                        } else {
                            ", con pérdidas nombradas"
                        }
                    );
                    self.vista_edl = Some(vista);
                }
                Some(Err(e)) => self.estado = e.to_string(),
                None => self.estado = "Abre primero un proyecto".into(),
            }
        }
        if let Some(vista) = &self.vista_edl {
            for nota in &vista.informe {
                ui.small(format!(
                    "{} {}",
                    if nota.perdida { "No entra:" } else { "Entra:" },
                    nota.detalle
                ));
            }
            if ui.button("Aplicar al montaje (deshacible)").clicked() {
                if let Some(vista) = self.vista_edl.take() {
                    *solicitud = Some(vista.solicitud);
                    self.estado = "Aplicando la importación…".into();
                }
            }
        }
    }

    fn grupo_sonido(&mut self, ui: &mut egui::Ui, journal: Option<&PathBuf>) {
        ui.heading("Sonido generado");
        ui.horizontal_wrapped(|ui| {
            for (dominio, nombre) in [
                (DominioSonido::BandaSonora, "Banda sonora"),
                (DominioSonido::Voz, "Voz en español"),
                (DominioSonido::Foley, "Foley"),
            ] {
                if ui
                    .selectable_label(self.sonido.dominio == dominio, nombre)
                    .clicked()
                {
                    self.sonido.dominio = dominio;
                }
            }
        });
        match self.sonido.dominio {
            DominioSonido::BandaSonora => {
                let mut quitar = None;
                for (i, (duracion, intensidad)) in self.sonido.escenas.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("Escena {}", i + 1));
                        ui.add(egui::Slider::new(duracion, 0.5..=120.0).text("s"));
                        ui.add(egui::Slider::new(intensidad, 0.0..=1.0).text("intensidad"));
                        if ui.button("Quitar").clicked() {
                            quitar = Some(i);
                        }
                    });
                }
                if let Some(i) = quitar {
                    self.sonido.escenas.remove(i);
                }
                if ui.button("Añadir escena").clicked() {
                    self.sonido.escenas.push((8.0, 0.5));
                }
                ui.add(egui::Slider::new(&mut self.sonido.tempo_bpm, 40.0..=200.0).text("Tempo"));
                ui.horizontal(|ui| {
                    ui.label("Modo");
                    for modo in ["menor", "mayor", "dorico", "mixolidio"] {
                        if ui
                            .selectable_label(self.sonido.modo == modo, modo)
                            .clicked()
                        {
                            self.sonido.modo = modo.into();
                        }
                    }
                });
            }
            DominioSonido::Voz => {
                ui.label("Texto de la narración");
                ui.text_edit_multiline(&mut self.sonido.texto);
                // Catálogo completo de voces (graves/agudas
                // naturales incluidas); id libre también vale:
                // ningún tipo de voz se rechaza.
                ui.label("Voz");
                egui::ScrollArea::vertical().max_height(140.0).show(ui, |ui| {
                    for voz in douno_core::voz_catalogo::CATALOGO_VOCES {
                        let etiqueta = format!("{} · {} · {}", voz.nombre, voz.tonalidad, voz.uso);
                        if ui
                            .selectable_label(self.sonido.voz_id == voz.id, etiqueta)
                            .clicked()
                        {
                            self.sonido.voz_id = voz.id.into();
                            self.sonido.velocidad = voz.velocidad_base as f32;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Id de voz (libre)");
                    ui.text_edit_singleline(&mut self.sonido.voz_id);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Emoción");
                    for emocion in [
                        "neutra",
                        "cinematografica",
                        "publicitaria",
                        "intima",
                        "energica",
                    ] {
                        if ui
                            .selectable_label(self.sonido.emocion == emocion, emocion)
                            .clicked()
                        {
                            self.sonido.emocion = emocion.into();
                        }
                    }
                });
                ui.add(egui::Slider::new(&mut self.sonido.velocidad, 0.5..=2.0).text("Velocidad"));
                ui.add(egui::Slider::new(&mut self.sonido.semitonos, -12.0..=12.0).text("Semitonos"));
                ui.add(egui::Slider::new(&mut self.sonido.peso_rr, 0.0..=4.0).text("Peso R/rr mexicana"));
                ui.checkbox(&mut self.sonido.modismos_mex, "Modismos mexas");
                ui.small("Kokoro local si el modelo está instalado; si no, vista previa por formantes declarada en el recibo, nunca otra voz en silencio.");
            }
            DominioSonido::Foley => {
                ui.horizontal_wrapped(|ui| {
                    for efecto in ["pasos", "impacto", "viento", "lluvia"] {
                        if ui
                            .selectable_label(self.sonido.efecto == efecto, efecto)
                            .clicked()
                        {
                            self.sonido.efecto = efecto.into();
                        }
                    }
                });
                if self.sonido.efecto == "pasos" {
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Superficie");
                        for superficie in ["madera", "concreto", "grava", "tierra"] {
                            if ui
                                .selectable_label(self.sonido.superficie == superficie, superficie)
                                .clicked()
                            {
                                self.sonido.superficie = superficie.into();
                            }
                        }
                    });
                    ui.add(egui::Slider::new(&mut self.sonido.cantidad, 1..=200).text("Pasos"));
                } else {
                    ui.add(
                        egui::Slider::new(&mut self.sonido.duracion_s, 0.5..=120.0)
                            .text("Duración s"),
                    );
                    ui.add(
                        egui::Slider::new(&mut self.sonido.intensidad, 0.0..=1.0)
                            .text("Intensidad"),
                    );
                }
            }
        }
        ui.horizontal(|ui| {
            ui.label("Semilla");
            ui.add(egui::DragValue::new(&mut self.sonido.semilla).range(0..=9999));
        });
        ui.horizontal(|ui| {
            ui.label("Archivo nuevo (.wav)");
            if self.destino_wav.is_empty() {
                if let Some(j) = journal {
                    self.destino_wav = j
                        .with_extension("generado.wav")
                        .to_string_lossy()
                        .into_owned();
                }
            }
            ui.text_edit_singleline(&mut self.destino_wav);
        });
        if ui.button("Generar sonido").clicked() {
            match self.sonido.generar(Path::new(&self.destino_wav)) {
                Ok(recibo) => {
                    self.estado = format!(
                        "{}: {:.1} s en {}. {}",
                        recibo.dominio, recibo.duracion_s, recibo.archivo, recibo.siguiente_paso
                    );
                }
                Err(e) => self.estado = e.to_string(),
            }
        }
    }

    fn grupo_relieve(
        &mut self,
        ui: &mut egui::Ui,
        revision: Option<u64>,
        cuadro: u64,
        solicitud: &mut Option<Request>,
    ) {
        ui.heading("Relieve 3D desde composición web");
        ui.text_edit_multiline(&mut self.relieve.html);
        ui.add(egui::Slider::new(&mut self.relieve.cuadro, 0..=3600).text("Cuadro capturado"));
        ui.add(egui::Slider::new(&mut self.relieve.inicio, 0..=54000).text("Entra en el cuadro"));
        ui.add(
            egui::Slider::new(&mut self.relieve.duracion_cuadros, 1..=3600)
                .text("Duración en cuadros"),
        );
        if ui
            .button("Añadir relieve al montaje (deshacible)")
            .clicked()
        {
            let id = self.id("relieve");
            match (revision, self.relieve.operacion(&id)) {
                (Some(revision), Ok(op)) => {
                    *solicitud = Some(solicitud_de(revision, &id, op));
                    self.estado = "Añadiendo el relieve…".into();
                }
                (None, _) => self.estado = "Abre primero un proyecto".into(),
                (_, Err(e)) => self.estado = e.to_string(),
            }
        }
        ui.separator();
        ui.heading("Gaussian Splatting desde foto");
        ui.horizontal(|ui| {
            ui.label("Foto PPM (P6)");
            ui.text_edit_singleline(&mut self.foto_ppm);
        });
        ui.horizontal(|ui| {
            if ui.button("Cargar foto").clicked() {
                match cargar_ppm(&self.foto_ppm) {
                    Ok(foto) => {
                        let pieza = PiezaSplats::desde_foto(&foto, cuadro, cuadro + 90);
                        self.estado = format!("Foto {}×{} lista para splats", foto.ancho, foto.alto);
                        self.splats = Some(ControlSplats { pieza });
                    }
                    Err(e) => self.estado = e.to_string(),
                }
            }
            if ui.button("Foto de ejemplo declarada").clicked() {
                let foto = douno_nucleos::foto3d::Foto::desde_fn(96, 72, |x, y| {
                    if (18..78).contains(&x) && (12..60).contains(&y) {
                        [220, 90, 40]
                    } else {
                        [12, 12, 32]
                    }
                });
                self.splats = Some(ControlSplats {
                    pieza: PiezaSplats::desde_foto(&foto, cuadro, cuadro + 90),
                });
                self.estado = "Ejemplo procedural para probar la órbita; carga tu foto para el resultado real".into();
            }
        });
        if let Some(control) = &mut self.splats {
            let p = &mut control.pieza;
            ui.add(egui::Slider::new(&mut p.paso, 1..=16).text("Detalle (paso de rejilla)"));
            ui.add(egui::Slider::new(&mut p.orbita_grados, -60..=60).text("Órbita °"));
            ui.add(egui::Slider::new(&mut p.inclinacion_grados, -45..=45).text("Inclinación °"));
            ui.add(
                egui::Slider::new(&mut p.distancia_milli, 1200..=4000).text("Distancia de cámara"),
            );
            ui.add(egui::Slider::new(&mut p.opacidad_milli, 0..=1000).text("Opacidad"));
            ui.add(egui::Slider::new(&mut p.start, 0..=54000).text("Entra en el cuadro"));
            if ui.button("Añadir splats al montaje (deshacible)").clicked() {
                self.contador += 1;
                let id = format!("splats:{}", self.contador);
                match (revision, control.operacion(&id)) {
                    (Some(revision), Ok(op)) => {
                        *solicitud = Some(solicitud_de(revision, &id, op));
                        self.estado = "Añadiendo los splats…".into();
                    }
                    (None, _) => self.estado = "Abre primero un proyecto".into(),
                    (_, Err(e)) => self.estado = e.to_string(),
                }
            }
        }
    }

    fn grupo_efectos(&mut self, ui: &mut egui::Ui) {
        ui.heading("Perspectiva plana nodal");
        ui.add(
            egui::Slider::new(&mut self.perspectiva.inclinacion_x, -1.0..=1.0)
                .text("Inclinación horizontal"),
        );
        ui.add(
            egui::Slider::new(&mut self.perspectiva.inclinacion_y, -1.0..=1.0)
                .text("Inclinación vertical"),
        );
        ui.add(egui::Slider::new(&mut self.perspectiva.escala, 0.25..=4.0).text("Escala"));
        ui.add(egui::Slider::new(&mut self.perspectiva.giro_grados, -180.0..=180.0).text("Giro °"));
        ui.small("En la vista nodal, el nodo «Perspectiva plana» usa estos mismos deslizadores y se enlaza al grafo creativo.");
        ui.separator();
        ui.heading("Efecto plugin aislado");
        ui.horizontal(|ui| {
            ui.label("Archivo del efecto (vacío = ejemplo incluido)");
            ui.text_edit_singleline(&mut self.plugin.archivo);
        });
        ui.checkbox(&mut self.plugin.activo, "Aplicar a la vista nodal");
        if ui.button("Probar el efecto aislado").clicked() {
            match self.plugin.cargar() {
                Ok((plugin, nombre)) => {
                    let mut pixeles: Vec<u8> = (0..64 * 64 * 3).map(|i| (i % 251) as u8).collect();
                    match studio::controles_nativos::aplicar_plugin_a_pixeles(&plugin, &mut pixeles)
                    {
                        Ok(informe) => {
                            self.estado = format!(
                                "{nombre}: aplicado con {} instrucciones dentro de su presupuesto, sin acceso a tus archivos",
                                informe.instrucciones
                            );
                        }
                        Err(e) => self.estado = e.to_string(),
                    }
                }
                Err(e) => self.estado = e.to_string(),
            }
        }
    }

    fn grupo_buscar(&mut self, ui: &mut egui::Ui, journal: Option<&PathBuf>) {
        ui.heading("Buscar una operación");
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.paleta.consulta);
            for (espacio, nombre) in [
                (douno_session::busqueda::Espacio::Luma, "Luma"),
                (douno_session::busqueda::Espacio::Douno, "DOUNO"),
            ] {
                if ui
                    .selectable_label(self.paleta.espacio == espacio, nombre)
                    .clicked()
                {
                    self.paleta.espacio = espacio;
                }
            }
            if ui.button("Buscar").clicked() {
                match self.paleta.buscar(journal.map(|j| j.as_path()), 20) {
                    Ok(r) => self.resultados = r,
                    Err(e) => self.estado = e.to_string(),
                }
            }
        });
        let mut destino = None;
        for resultado in &self.resultados {
            let op = &resultado.resultado.operacion;
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        resultado.resultado.disponible,
                        egui::Button::new(&op.titulo),
                    )
                    .clicked()
                {
                    destino = Some(ControlPaleta::destino(&op.id));
                }
                if let Some(motivo) = &resultado.resultado.motivo_no_disponible {
                    ui.small(motivo);
                }
            });
            ui.small(&resultado.siguiente_paso);
        }
        match destino {
            Some(DestinoControl::Edl) => self.grupo = 0,
            Some(DestinoControl::GenAudio) => {
                self.sonido.dominio = DominioSonido::BandaSonora;
                self.grupo = 1;
            }
            Some(DestinoControl::Voz) => {
                self.sonido.dominio = DominioSonido::Voz;
                self.grupo = 1;
            }
            Some(DestinoControl::RelieveWeb | DestinoControl::Splats) => self.grupo = 2,
            Some(DestinoControl::PerspectivaPlana | DestinoControl::PluginWasm) => self.grupo = 3,
            Some(DestinoControl::Panel(clase)) => {
                self.estado = format!("«{clase}» se abre en su panel experto del editor");
            }
            Some(DestinoControl::Sesion(id)) => {
                self.estado = format!("«{id}» es una operación de sesión del editor");
            }
            None => {}
        }
    }
}

fn solicitud_de(revision: u64, id: &str, op: Edit) -> Request {
    Request {
        expected_revision: revision,
        request_id: format!("controles:{id}:{revision}"),
        change: Action::Edit { ops: vec![op] },
    }
}

/// PPM P6 acotado y reducido a la rejilla de splats (≤160 px).
fn cargar_ppm(ruta: &str) -> Result<douno_nucleos::foto3d::Foto> {
    let bytes = std::fs::read(ruta)
        .map_err(|e| Box::<dyn std::error::Error + Send + Sync>::from(format!("foto: {e}")))?;
    let mut partes = bytes.splitn(2, |b| *b == b'\n');
    if partes.next() != Some(b"P6".as_slice()) {
        return Err(Box::<dyn std::error::Error + Send + Sync>::from(
            "foto: se espera PPM binario (P6)",
        ));
    }
    let resto = partes.next().unwrap_or_default();
    let mut tokens = resto.splitn(4, |b| b.is_ascii_whitespace());
    let ancho: u32 = std::str::from_utf8(tokens.next().unwrap_or_default())
        .unwrap_or_default()
        .parse()
        .map_err(|_| Box::<dyn std::error::Error + Send + Sync>::from("foto: ancho ilegible"))?;
    let alto: u32 = std::str::from_utf8(tokens.next().unwrap_or_default())
        .unwrap_or_default()
        .parse()
        .map_err(|_| Box::<dyn std::error::Error + Send + Sync>::from("foto: alto ilegible"))?;
    let maximo: u32 = std::str::from_utf8(tokens.next().unwrap_or_default())
        .unwrap_or_default()
        .parse()
        .map_err(|_| Box::<dyn std::error::Error + Send + Sync>::from("foto: máximo ilegible"))?;
    let datos = tokens.next().unwrap_or_default();
    if maximo != 255 || !(2..=4096).contains(&ancho) || !(2..=4096).contains(&alto) {
        return Err(Box::<dyn std::error::Error + Send + Sync>::from(
            "foto: tamaño o máximo fuera de cotas",
        ));
    }
    if datos.len() < (ancho * alto * 3) as usize {
        return Err(Box::<dyn std::error::Error + Send + Sync>::from(
            "foto: píxeles truncados",
        ));
    }
    let paso = (ancho.max(alto) as f32 / 160.0).ceil().max(1.0) as u32;
    let (w, h) = (ancho.div_ceil(paso), alto.div_ceil(paso));
    let mut pixeles = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y * paso) * ancho + x * paso) * 3) as usize;
            pixeles.push([datos[i], datos[i + 1], datos[i + 2]]);
        }
    }
    douno_nucleos::foto3d::Foto::nueva(w, h, pixeles)
        .map_err(|e| Box::<dyn std::error::Error + Send + Sync>::from(e.motivo))
}
