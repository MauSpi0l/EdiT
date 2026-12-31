//! Inspector contextual: clasificación de presentación de las
//! secciones reales del inspector, con recomendación derivada de la
//! selección y motivo en lenguaje de editor.
//!
//! Sin autoridad nueva: no crea comandos ni estado de edición; solo
//! decide qué se muestra primero. La recomendación nunca cambia la
//! pestaña por el usuario (eso roba el control al editar): se marca
//! con ● y su motivo, y el usuario decide. «Todo» siempre disponible:
//! lo contextual ordena, no esconde capacidades.
//!
//! Brecha que cierra (paquete 4-5-7): no existía sección de sonido
//! (un clip de diálogo/música caía en «Texto») y nada derivaba la
//! sección de lo seleccionado ni explicaba por qué.
use eframe::egui::Ui;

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

/// Pestañas con la recomendada marcada (● + motivo al pasar). No
/// cambia `section`: la elección sigue siendo del editor.
pub fn tabs_con_recomendada(
    ui: &mut Ui,
    section: &mut Section,
    recomendada: Option<(Section, &'static str)>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().button_padding.x = 4.;
        ui.spacing_mut().item_spacing.x = 1.;
        for v in Section::ORDEN {
            let es_recomendada = recomendada.is_some_and(|(s, _)| s == v);
            let etiqueta = if es_recomendada {
                format!("● {}", v.etiqueta())
            } else {
                v.etiqueta().to_string()
            };
            let respuesta = ui.selectable_value(section, v, etiqueta);
            if es_recomendada {
                if let Some((_, motivo)) = recomendada {
                    respuesta.on_hover_text(motivo);
                }
            }
        }
    });
    if let Some((s, motivo)) = recomendada {
        if *section != s && *section != Section::All {
            ui.small(format!(
                "Sugerido para tu selección: {} — {motivo}",
                s.etiqueta()
            ));
        }
    }
}

pub fn group(ui: &mut Ui, tab: Section, section: Section, label: &str, body: impl FnOnce(&mut Ui)) {
    if tab.shows(section) {
        ui.collapsing(label, body);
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
