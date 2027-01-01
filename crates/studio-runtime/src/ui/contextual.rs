//! Inspector contextual: clasificación de presentación de las
//! secciones reales del inspector, con recomendación derivada de la
//! selección y motivo en lenguaje de editor.
//!
//! Sin autoridad nueva: no crea comandos ni estado de edición; solo
//! decide qué se muestra primero. La recomendación nunca cambia la
//! pestaña por el usuario (eso roba el control al editar): se marca
//! con un punto y su motivo, y el usuario decide. «Todo» siempre
//! disponible: lo contextual ordena, no esconde capacidades.
//!
//! Las pestañas son texto subrayado en una fila, sin cajas ni línea
//! descriptiva: para qué sirve cada rubro vive en su tooltip y el
//! inspector empieza directamente en los controles directos.
use crate::desktop_components::{self as components, Icono};
use crate::desktop_ui::{tokens, Rubro};
use eframe::egui::{self, Color32, FontId, RichText, Ui};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    All,
    Edit,
    Color,
    Graphics,
    Mask,
    Motion,
    Audio,
}

impl Section {
    pub fn shows(self, section: Self) -> bool {
        self == Self::All || self == section
    }
    pub fn etiqueta(self) -> &'static str {
        match self {
            Section::Edit => "Clip",
            Section::Motion => "Movimiento",
            Section::Color => "Color",
            Section::Graphics => "Texto",
            Section::Mask => "Máscara",
            Section::Audio => "Sonido",
            Section::All => "Todo",
        }
    }
    pub const ORDEN: [Section; 7] = [
        Section::Edit,
        Section::Motion,
        Section::Color,
        Section::Graphics,
        Section::Mask,
        Section::Audio,
        Section::All,
    ];

    /// Rubro al que pertenece la pestaña (`None` en «Todo», que es
    /// neutro a propósito: no es un territorio, es todos).
    pub fn rubro(self) -> Option<Rubro> {
        match self {
            Section::Edit | Section::Mask => Some(Rubro::Video),
            Section::Motion => Some(Rubro::TresD),
            Section::Color => Some(Rubro::Color),
            Section::Graphics => Some(Rubro::Graficos),
            Section::Audio => Some(Rubro::Audio),
            Section::All => None,
        }
    }

    /// Silueta propia: máscara y movimiento no se confunden con
    /// su rubro aunque compartan familia de color.
    pub fn icono(self) -> Icono {
        match self {
            Section::Edit => Icono::Video,
            Section::Motion => Icono::Movimiento,
            Section::Color => Icono::Color,
            Section::Graphics => Icono::Graficos,
            Section::Mask => Icono::Mascara,
            Section::Audio => Icono::Audio,
            Section::All => Icono::Todo,
        }
    }

    pub fn color(self) -> Color32 {
        self.rubro().map_or(tokens::MUTED, |r| r.color())
    }

    /// Una línea: para qué sirve esta pestaña.
    pub fn descripcion(self) -> &'static str {
        match self {
            Section::Edit => "Corte, tiempo, velocidad y pista del clip seleccionado.",
            Section::Motion => "Posición, escala, giro y cámara: el clip en el espacio, también en 3D.",
            Section::Color => "Exposición, balance, curvas y look, con scopes para medir.",
            Section::Graphics => "Texto y títulos: tipografía, animación y estilo sobre el video.",
            Section::Mask => "Aísla un sujeto o zona para tratarla aparte del resto.",
            Section::Audio => "Ganancia, limpieza de diálogo, automatización y mezcla.",
            Section::All => "Todas las secciones del inspector, sin filtrar por tu selección.",
        }
    }
}

/// Qué hay seleccionado, en términos de edición (lo deriva la
/// superficie desde el journal; aquí no se lee el documento).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seleccion {
    #[default]
    Ninguna,
    Video {
        /// El clip trae máscara/roto/tracking activo.
        con_mascara: bool,
        /// El material o la entrega es HDR.
        hdr: bool,
    },
    /// Diálogo o música: restauración, automatización, mezcla.
    Audio,
    Grafico,
}

impl Seleccion {
    /// Sección recomendada y motivo llano. `None` sin selección: no
    /// se recomienda nada en vez de adivinar.
    pub fn recomendada(self) -> Option<(Section, &'static str)> {
        match self {
            Seleccion::Ninguna => None,
            Seleccion::Audio => Some((
                Section::Audio,
                "clip de sonido: ganancia, restauración y automatización",
            )),
            Seleccion::Grafico => {
                Some((Section::Graphics, "gráfico seleccionado: texto y animación"))
            }
            Seleccion::Video {
                con_mascara: true, ..
            } => Some((Section::Mask, "el clip lleva máscara o seguimiento activo")),
            Seleccion::Video { hdr: true, .. } => Some((
                Section::Color,
                "material HDR: color y trim HDR/SDR con scopes",
            )),
            Seleccion::Video { .. } => {
                Some((Section::Edit, "clip de video: corte, tiempo y pista"))
            }
        }
    }
}

/// Alto de pestaña: LUMA espacioso, DOUNO denso, misma identidad.
fn alto_pestana(luma: bool) -> f32 {
    if luma { 34.0 } else { 28.0 }
}

/// Un grupo del inspector nace abierto cuando su sección es la del
/// espacio activo (controles directos, sin clic previo) y cerrado
/// en «Todo», donde manda el agrupamiento. El usuario puede
/// desplegar/plegar y egui recuerda su elección.
fn grupo_abierto_por_defecto(tab: Section, section: Section) -> bool {
    tab == section
}

/// Pestañas de texto subrayado en una sola fila, con la recomendada
/// marcada (punto + motivo al pasar). Sin cajas, sin iconos de rubro
/// y sin línea descriptiva: la descripción vive en el tooltip y el
/// inspector empieza directamente en los controles. No cambia
/// `section` por su cuenta: la elección sigue siendo del editor.
pub fn tabs_con_recomendada(
    ui: &mut Ui,
    section: &mut Section,
    recomendada: Option<(Section, &'static str)>,
) {
    tabs_con_recomendada_espacio(ui, section, recomendada, false)
}

/// Divulgación progresiva por espacio: LUMA muestra lo esencial
/// (sin Máscara ni Todo); DOUNO revela el inspector completo.
/// La selección y el historial no cambian al conmutar.
pub fn tabs_con_recomendada_espacio(
    ui: &mut Ui,
    section: &mut Section,
    recomendada: Option<(Section, &'static str)>,
    luma: bool,
) {
    if luma && matches!(*section, Section::Mask | Section::All) {
        *section = recomendada.map(|(s, _)| s).filter(|s| !matches!(s, Section::Mask | Section::All)).unwrap_or(Section::Edit);
    }
    let visibles: Vec<Section> = Section::ORDEN
        .into_iter()
        .filter(|v| !luma || !matches!(v, Section::Mask | Section::All))
        .collect();
    // Una fila siempre: si el panel es estrecho la fuente cede lo
    // justo en vez de envolver a una segunda fila de pestañas.
    let base = if luma { 13.0 } else { 12.5 };
    let aire = if luma { 14.0 } else { 10.0 };
    let ancho_texto = |ui: &Ui, fuente: f32| {
        visibles
            .iter()
            .map(|v| {
                ui.painter()
                    .layout_no_wrap(
                        v.etiqueta().to_owned(),
                        FontId::proportional(fuente),
                        tokens::TEXT,
                    )
                    .size()
                    .x
                    + 2.0
            })
            .sum::<f32>()
            + aire * visibles.len().saturating_sub(1) as f32
    };
    let disponible = ui.available_width();
    let total = ancho_texto(ui, base);
    let fuente = if total > disponible && total > 0.0 {
        (base * disponible / total).max(9.5)
    } else {
        base
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = aire;
        for v in visibles {
            let es_recomendada = recomendada.is_some_and(|(s, _)| s == v);
            let respuesta = components::pestana_texto(
                ui,
                *section == v,
                v.etiqueta(),
                alto_pestana(luma),
                fuente,
                es_recomendada && *section != v,
            );
            if respuesta.clicked() {
                *section = v;
            }
            let ayuda = match recomendada {
                Some((s, motivo)) if s == v => {
                    format!("{} — {}\nSugerido: {motivo}", v.etiqueta(), v.descripcion())
                }
                _ => format!("{} — {}", v.etiqueta(), v.descripcion()),
            };
            respuesta.on_hover_text(ayuda);
        }
    });
    ui.separator();
}

/// Secciones del inspector como un solo menú contenido, para
/// espacios que ya tienen su propia fila (Color: Clip/Capas).
/// Así no hay doble fila Clip/Capas + pestañas: la fila de Color
/// lleva Clip · Capas · sección actual, y el resto de
/// secciones vive en este menú acotado, nunca a pantalla
/// completa. La recomendada se marca sin cambiar la elección.
pub fn menu_secciones(
    ui: &mut Ui,
    section: &mut Section,
    recomendada: Option<(Section, &'static str)>,
    luma: bool,
) {
    if luma && matches!(*section, Section::Mask | Section::All) {
        *section = recomendada
            .map(|(s, _)| s)
            .filter(|s| !matches!(s, Section::Mask | Section::All))
            .unwrap_or(Section::Color);
    }
    // Sin glifo ▾ (la fuente real lo pinta como tofu): el hueco
    // final de la etiqueta lo ocupa un chevron vectorial.
    let etiqueta = format!(
        "{}    ",
        if *section == Section::Edit {
            "Edición"
        } else {
            section.etiqueta()
        }
    );
    let respuesta = components::menu_texto(ui, &etiqueta, alto_pestana(luma), |ui| {
        for v in Section::ORDEN {
            if luma && matches!(v, Section::Mask | Section::All) {
                continue;
            }
            // En Color, «Clip» ya es el otro lado de Capas: aquí
            // se nombra por lo que contiene para no duplicar.
            let nombre = if v == Section::Edit {
                "Edición del clip"
            } else {
                v.etiqueta()
            };
            let marca = if recomendada.is_some_and(|(s, _)| s == v) && *section != v {
                " · sugerido"
            } else {
                ""
            };
            if ui
                .selectable_label(*section == v, format!("{nombre}{marca}"))
                .on_hover_text(v.descripcion())
                .clicked()
            {
                *section = v;
                ui.close_menu();
            }
        }
    });
    let c = egui::pos2(respuesta.rect.right() - 7.0, respuesta.rect.center().y);
    let trazo = egui::Stroke::new(1.5, tokens::MUTED);
    ui.painter().line_segment([c + egui::vec2(-3.5, -2.0), c + egui::vec2(0.0, 2.0)], trazo);
    ui.painter().line_segment([c + egui::vec2(0.0, 2.0), c + egui::vec2(3.5, -2.0)], trazo);
    respuesta.on_hover_text("Cambiar sección del inspector");
}

/// Grupo directo del inspector: encabezado desplegable de texto y
/// controles dentro, sin tarjeta. Abierto
/// por defecto en su espacio; agrupado y plegable en «Todo».
pub fn group(ui: &mut Ui, tab: Section, section: Section, label: &str, body: impl FnOnce(&mut Ui)) {
    if tab.shows(section) {
        egui::CollapsingHeader::new(
            RichText::new(label)
                .size(12.5)
                .strong()
                .color(tokens::TEXT),
        )
        .id_salt(("inspector-grupo", section.etiqueta(), label))
        .default_open(grupo_abierto_por_defecto(tab, section))
        .show(ui, body);
    }
}

#[test]
fn desktop_sequence_contextual_visibility() {
    for tab in [
        Section::Edit,
        Section::Color,
        Section::Graphics,
        Section::Mask,
        Section::Motion,
        Section::Audio,
    ] {
        assert!(Section::All.shows(tab));
        assert!(tab.shows(tab));
        assert!(!tab.shows(Section::All));
    }
    assert!(!Section::Color.shows(Section::Motion));
    assert!(!Section::Audio.shows(Section::Graphics));
    // Controles directos: el grupo de la sección activa nace
    // abierto; en «Todo» nace agrupado/plegado.
    assert!(grupo_abierto_por_defecto(Section::Motion, Section::Motion));
    assert!(!grupo_abierto_por_defecto(Section::All, Section::Motion));
    assert!(!grupo_abierto_por_defecto(Section::Color, Section::Motion));
}

#[test]
fn pestanas_diferenciadas_por_rubro_con_descripcion() {
    // Cada pestaña de territorio tiene rubro, color e icono; «Todo»
    // es neutro. Movimiento (3D azul) no se confunde con Gráficos
    // (magenta) ni con Clip (cian).
    assert_eq!(Section::Edit.rubro(), Some(Rubro::Video));
    assert_eq!(Section::Motion.rubro(), Some(Rubro::TresD));
    assert_eq!(Section::Color.rubro(), Some(Rubro::Color));
    assert_eq!(Section::Graphics.rubro(), Some(Rubro::Graficos));
    assert_eq!(Section::Audio.rubro(), Some(Rubro::Audio));
    assert_eq!(Section::All.rubro(), None);
    assert_ne!(Section::Motion.color(), Section::Graphics.color());
    assert_ne!(Section::Motion.color(), Section::Edit.color());
    assert_ne!(Section::Mask.icono(), Section::Edit.icono());
    assert_ne!(Section::Motion.icono(), Section::Graphics.icono());
    for seccion in Section::ORDEN {
        assert!(seccion.descripcion().len() > 20, "{} sin descripción", seccion.etiqueta());
        assert!(!seccion.etiqueta().is_empty());
    }
    assert_eq!(alto_pestana(true), 34.0);
    assert_eq!(alto_pestana(false), 28.0);
}

#[test]
fn recomendada_por_seleccion_con_motivo() {
    assert_eq!(Seleccion::Ninguna.recomendada(), None);
    assert_eq!(
        Seleccion::Audio.recomendada().map(|(s, _)| s),
        Some(Section::Audio)
    );
    assert_eq!(
        Seleccion::Grafico.recomendada().map(|(s, _)| s),
        Some(Section::Graphics)
    );
    // Máscara manda sobre HDR: es lo que el editor está tocando.
    assert_eq!(
        Seleccion::Video {
            con_mascara: true,
            hdr: true
        }
        .recomendada()
        .map(|(s, _)| s),
        Some(Section::Mask)
    );
    assert_eq!(
        Seleccion::Video {
            con_mascara: false,
            hdr: true
        }
        .recomendada()
        .map(|(s, _)| s),
        Some(Section::Color)
    );
    assert_eq!(
        Seleccion::Video {
            con_mascara: false,
            hdr: false
        }
        .recomendada()
        .map(|(s, _)| s),
        Some(Section::Edit)
    );
    // Todo motivo es llano y no vacío.
    for sel in [
        Seleccion::Audio,
        Seleccion::Grafico,
        Seleccion::Video {
            con_mascara: true,
            hdr: false,
        },
    ] {
        let (_, motivo) = sel.recomendada().unwrap();
        assert!(motivo.len() > 10);
    }
}
