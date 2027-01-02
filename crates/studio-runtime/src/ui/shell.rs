//! Presentation-only geometry and navigation for Sequence Studio.
//!
//! Responsive rule, Premiere-style: side panels are proportional
//! with minimums, and their maximums are budgeted together so the
//! centre (monitor) is never crushed — even with both panels dragged
//! to their widest, or after shrinking the window with wide panels
//! remembered by egui (the width range clamps them back).
use eframe::egui::{self};
use crate::desktop_ui;

/// Espacios de trabajo del shell. Son arreglos espaciales sobre el
/// mismo proyecto, selección, cursor e historial: cambiar de espacio
/// nunca copia el documento ni crea otro journal. Motion, VFX y 3D
/// comparten motores con Gráficos/Edición, pero cada uno recuerda su
/// propia distribución (biblioteca, inspector, visor y pistas).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EspacioTrabajo {
    Montaje,
    #[default]
    Edicion,
    Color,
    Audio,
    Motion,
    Vfx,
    TresD,
    Exportacion,
}

/// Énfasis espacial de un espacio: qué zona manda al entrar. Solo
/// presentación; no cambia selección ni comandos.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enfasis {
    Biblioteca,
    Timeline,
    Visor,
    /// Lienzo de trabajo junto al visor: grafo nodal (VFX) o
    /// curvas (Motion). Manda la superficie visual, no el texto.
    Lienzo,
    Entrega,
}

/// Distribución inicial de un espacio. Las fracciones son del ancho
/// de ventana (izquierda/derecha) y del alto útil (fila superior);
/// el usuario puede arrastrar y su ajuste se recuerda por espacio.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disposicion {
    pub biblioteca: bool,
    pub inspector: bool,
    pub doble_visor: bool,
    pub izquierda: f32,
    pub derecha: f32,
    pub superior: f32,
    /// 0 auto, 1 baja, 2 alta (misma escala que la suite).
    pub fila_pistas: u8,
    pub enfasis: Enfasis,
}

impl EspacioTrabajo {
    pub const TODOS: [Self; 8] = [
        Self::Montaje,
        Self::Edicion,
        Self::Color,
        Self::Audio,
        Self::Motion,
        Self::Vfx,
        Self::TresD,
        Self::Exportacion,
    ];

    pub fn nombre(self) -> &'static str {
        match self {
            Self::Montaje => "Montaje",
            Self::Edicion => "Edición",
            Self::Color => "Color",
            Self::Audio => "Audio",
            Self::Motion => "Motion",
            Self::Vfx => "VFX",
            Self::TresD => "3D",
            Self::Exportacion => "Exportación",
        }
    }

    /// Subtítulo corto de la barra superior (solo si la pestaña da
    /// para icono, título y subtítulo sin recortar).
    pub fn subtitulo(self) -> &'static str {
        match self {
            Self::Montaje => "ORDENA TUS TOMAS",
            Self::Edicion => "CORTA Y DA RITMO",
            Self::Color => "LUZ Y TONO",
            Self::Audio => "VOZ Y MEZCLA",
            Self::Motion => "TÍTULOS EN MOVIMIENTO",
            Self::Vfx => "EFECTOS Y MÁSCARAS",
            Self::TresD => "ESCENA Y CÁMARA",
            Self::Exportacion => "MÁSTER Y QC",
        }
    }

    pub fn indice(self) -> usize {
        Self::TODOS.iter().position(|e| *e == self).unwrap_or(1)
    }

    /// Lógica espacial propia de cada espacio:
    /// Montaje manda la biblioteca con doble visor; Edición, la
    /// timeline; Color, visor grande e inspector de grado; Audio,
    /// pistas altas para la mezcla; Motion/VFX/3D, visor y lienzo
    /// (curvas, grafo, viewport) protagonistas sin panel central
    /// de texto: biblioteca solo donde aporta (efectos en VFX),
    /// inspector estrecho y solo con selección, fila superior alta
    /// y pistas bajas; Exportación, salida a la izquierda e
    /// inspector de entrega.
    pub fn disposicion(self) -> Disposicion {
        match self {
            Self::Montaje => Disposicion {
                biblioteca: true, inspector: false, doble_visor: true,
                izquierda: 0.21, derecha: 0.23, superior: 0.58,
                fila_pistas: 0, enfasis: Enfasis::Biblioteca,
            },
            Self::Edicion => Disposicion {
                biblioteca: true, inspector: true, doble_visor: false,
                izquierda: 0.20, derecha: 0.23, superior: 0.54,
                fila_pistas: 0, enfasis: Enfasis::Timeline,
            },
            Self::Color => Disposicion {
                biblioteca: true, inspector: true, doble_visor: false,
                izquierda: 0.21, derecha: 0.25, superior: 0.64,
                fila_pistas: 1, enfasis: Enfasis::Visor,
            },
            Self::Audio => Disposicion {
                biblioteca: true, inspector: true, doble_visor: false,
                izquierda: 0.20, derecha: 0.25, superior: 0.48,
                fila_pistas: 2, enfasis: Enfasis::Timeline,
            },
            // Sin biblioteca: las capas viven en un menú contenido
            // de la barra y el lienzo de curvas junto al visor.
            Self::Motion => Disposicion {
                biblioteca: false, inspector: true, doble_visor: false,
                izquierda: 0.20, derecha: 0.24, superior: 0.70,
                fila_pistas: 1, enfasis: Enfasis::Lienzo,
            },
            // Biblioteca de efectos estrecha; el grafo manda.
            Self::Vfx => Disposicion {
                biblioteca: true, inspector: true, doble_visor: false,
                izquierda: 0.20, derecha: 0.24, superior: 0.68,
                fila_pistas: 1, enfasis: Enfasis::Lienzo,
            },
            // Sin biblioteca: objetos en menú contenido y viewport
            // 3D como lienzo junto al visor de programa.
            Self::TresD => Disposicion {
                biblioteca: false, inspector: true, doble_visor: false,
                izquierda: 0.18, derecha: 0.24, superior: 0.72,
                fila_pistas: 1, enfasis: Enfasis::Visor,
            },
            Self::Exportacion => Disposicion {
                biblioteca: true, inspector: true, doble_visor: false,
                izquierda: 0.22, derecha: 0.23, superior: 0.58,
                fila_pistas: 1, enfasis: Enfasis::Entrega,
            },
        }
    }
}

/// Modo responsivo de la ventana. El espacio conserva su lógica
/// espacial (énfasis) en los tres modos; lo que cambia es qué
/// paneles de apoyo caben sin aplastar visor/timeline. Nunca toca
/// el documento ni la distribución guardada: es solo la vista de
/// este tamaño de ventana, y al crecer vuelve tal cual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModoResponsivo {
    /// ≥1100×620: disposición completa del espacio.
    Completo,
    /// ≥820×520: sin doble visor; biblioteca solo donde manda
    /// (Montaje/VFX/Exportación), inspector solo donde se edita
    /// con selección (Color/Audio/Motion/VFX/3D/Exportación).
    Compacto,
    /// Ventana pequeña: visor + timeline mandan; biblioteca e
    /// inspector se retiran (siguen a un atajo/menú, no se pierden).
    Minimo,
}

impl ModoResponsivo {
    pub fn de_tamano(ancho: f32, alto: f32) -> Self {
        if ancho >= 1100.0 && alto >= 620.0 {
            Self::Completo
        } else if ancho >= 820.0 && alto >= 520.0 {
            Self::Compacto
        } else {
            Self::Minimo
        }
    }
}

impl EspacioTrabajo {
    /// Disposición de este espacio para un tamaño de ventana.
    pub fn disposicion_responsiva(self, ancho: f32, alto: f32) -> Disposicion {
        let mut d = self.disposicion();
        match ModoResponsivo::de_tamano(ancho, alto) {
            ModoResponsivo::Completo => d,
            ModoResponsivo::Compacto => {
                d.doble_visor = false;
                d.biblioteca = d.biblioteca
                    && matches!(self, Self::Montaje | Self::Vfx | Self::Exportacion);
                d.inspector = d.inspector
                    && !matches!(self, Self::Montaje | Self::Edicion);
                d.superior = d.superior.min(0.62);
                if self != Self::Audio {
                    d.fila_pistas = d.fila_pistas.min(1);
                }
                d
            }
            ModoResponsivo::Minimo => {
                d.biblioteca = false;
                d.inspector = false;
                d.doble_visor = false;
                d.superior = 0.52;
                d.fila_pistas = 1;
                d
            }
        }
    }
}

/// Alto fijo de la barra de transporte: siempre visible bajo el
/// visor, en todo espacio y también sin proyecto (deshabilitada).
pub const ALTO_TRANSPORTE: f32 = 40.0;
/// Cromo fijo sobre el visor (cabecera del monitor + tira de
/// herramientas del espacio). Reservar lo mismo en todo espacio es
/// lo que hace estable el tamaño del visor al cambiar de espacio.
pub const CROMO_VISOR: f32 = 72.0;

/// Alto estable del visor: sale del ancho útil y del aspecto del
/// proyecto, acotado por el alto disponible menos cromo y transporte,
/// y cuantizado a la retícula de 8 px. No depende del espacio, de la
/// selección ni de qué controles estén abiertos: al conmutar
/// Montaje/Color/Motion/VFX/3D el visor no salta de tamaño.
pub fn alto_visor_estable(ancho: f32, alto_disponible: f32, aspecto: f32) -> f32 {
    let aspecto = if aspecto.is_finite() && aspecto > 0.1 { aspecto } else { 16.0 / 9.0 };
    let deseado = ancho.max(80.0) / aspecto;
    let maximo = (alto_disponible - CROMO_VISOR - ALTO_TRANSPORTE).max(120.0);
    let alto = deseado.min(maximo).max(120.0_f32.min(maximo));
    // Cuantizar hacia abajo a 8 px: microcambios de panel no mueven
    // el visor; solo un cambio real de ventana/aspecto lo hace.
    (alto / 8.0).floor() * 8.0
}

#[derive(Clone, Copy, Debug)]
struct Widths { left: f32, right: f32, left_max: f32, right_max: f32 }

/// Centre width that must survive both side panels at maximum:
/// 48 % of the window, between 480 and 920 px. At 1280 that is
/// 614 px of monitor no matter how the panels were left — the
/// canvas is the protagonist, panels are support.
fn center_min(w: f32) -> f32 {
    (w * 0.48).clamp(480.0, 920.0)
}

fn widths(w: f32) -> Widths {
    let side_budget = (w - center_min(w)).max(384.0);
    let left_max = (w * 0.26).min(side_budget * 0.47).max(184.0);
    let right_max = (w * 0.30).min(side_budget * 0.53).max(200.0);
    Widths {
        left: (w * 0.20).clamp(184.0, left_max),
        right: (w * 0.23).clamp(200.0, right_max),
        left_max,
        right_max,
    }
}

pub fn left_panel(ctx: &egui::Context) -> egui::SidePanel {
    let panel = egui::SidePanel::left("v2-project").default_width(255.0).resizable(true);
    if !desktop_ui::enabled() { return panel; }
    let w = widths(ctx.screen_rect().width());
    panel.width_range(184.0..=w.left_max).default_width(w.left)
}

pub fn right_panel(ctx: &egui::Context) -> egui::SidePanel {
    let panel = egui::SidePanel::right("v2-inspector").default_width(245.0).resizable(true);
    if !desktop_ui::enabled() { return panel; }
    let w = widths(ctx.screen_rect().width());
    panel.width_range(200.0..=w.right_max).default_width(w.right)
}

/// Use task-specific IDs so egui keeps each resize gesture in its own space.
/// The saved fraction is honoured inside the responsive range, so a
/// panel left wide on a big screen is clamped — never crushing the
/// centre — when the window shrinks.
pub fn task_panel(id: egui::Id, screen: f32, fraction: f32, left: bool) -> egui::SidePanel {
    let w = widths(screen);
    let (panel, range) = if left {
        (egui::SidePanel::left(id.with("library")), 184.0..=w.left_max)
    } else {
        (egui::SidePanel::right(id.with("inspector")), 200.0..=w.right_max)
    };
    let default = (screen * fraction).clamp(*range.start(), *range.end());
    panel.default_width(default).width_range(range).resizable(true)
}

fn monitor_height_for(available: f32, restyle: bool) -> f32 {
    if !restyle { return (available * 0.42).clamp(100.0, 300.0); }
    // Keep room for the editing toolbar and timeline; no change to frame math.
    (available * 0.55).clamp(100.0, (available - 216.0).clamp(100.0, 560.0))
}

pub fn monitor_height(available: f32) -> f32 {
    monitor_height_for(available, desktop_ui::enabled())
}

/// Compact windows preserve the existing column layout. The caller freezes the
/// mode during a clip drag or graphic gesture so widget geometry is not reparented.
pub fn wide_layout(size: egui::Vec2, restyle: bool) -> bool {
    restyle && size.x >= 1100.0 && size.y >= 620.0
}

fn instrument_widths(width:f32)->(f32,f32){
    // Los scopes son protagonistas en Color: el panel de
    // instrumentos gana pantalla (30 % por defecto, hasta 560)
    // y la línea de tiempo conserva al menos 640 px útiles.
    let max=(width*0.36).min(width-640.).clamp(260.,560.);
    ((width*0.30).clamp(300.,max),max)
}

pub fn instruments_panel(width:f32)->egui::SidePanel{
    let (default,max)=instrument_widths(width);
    // Mínimo 300: por debajo, la única fila del scope
    // (instrumentos · Auto · refresco · HDR) ya no cabe legible.
    egui::SidePanel::right("v2-instruments").resizable(true).default_width(default).width_range(300.0..=max.max(300.))
}

/// Height bounds for the resizable upper row. The timeline below
/// needs its toolbar, ruler and tracks — about 216 px — not the
/// 348 px reserved before, which crushed the monitor at 760 px tall
/// and left a dead band under the tracks.
pub fn upper_heights(available: f32) -> (f32, f32, f32) {
    let min = 264.0_f32.min((available - 180.0).max(80.0));
    let max = (available - 216.0).max(min);
    ((available * 0.58).clamp(min, max), min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_ocho_espacios_con_disposicion_propia() {
        let nombres: Vec<_> = EspacioTrabajo::TODOS.iter().map(|e| e.nombre()).collect();
        assert_eq!(
            nombres,
            ["Montaje", "Edición", "Color", "Audio", "Motion", "VFX", "3D", "Exportación"]
        );
        // Cada espacio tiene lógica espacial distinguible y válida.
        let disposiciones: Vec<_> = EspacioTrabajo::TODOS.iter().map(|e| e.disposicion()).collect();
        for (i, d) in disposiciones.iter().enumerate() {
            assert!((0.02..=0.5).contains(&d.izquierda), "{i}");
            assert!((0.02..=0.5).contains(&d.derecha), "{i}");
            assert!((0.1..=0.99).contains(&d.superior), "{i}");
            assert!(d.fila_pistas <= 2, "{i}");
            assert!(
                !disposiciones[i + 1..].contains(d),
                "disposición repetida en {i}: cada espacio manda distinto"
            );
        }
        // Montaje es el único con doble visor de arranque; Audio deja
        // la fila superior más baja para dar pistas altas a la mezcla;
        // 3D y Color dan el visor más alto.
        assert!(EspacioTrabajo::Montaje.disposicion().doble_visor);
        assert!(EspacioTrabajo::TODOS[1..].iter().all(|e| !e.disposicion().doble_visor));
        assert!(
            EspacioTrabajo::Audio.disposicion().superior
                < EspacioTrabajo::Edicion.disposicion().superior
        );
        assert!(
            EspacioTrabajo::TresD.disposicion().superior
                > EspacioTrabajo::Motion.disposicion().superior
        );
        assert_eq!(EspacioTrabajo::Exportacion.disposicion().enfasis, Enfasis::Entrega);
        // Motion/VFX/3D: visor+lienzo protagonistas. Sin biblioteca
        // en Motion/3D, inspector estrecho (≤24 %) y fila superior
        // alta: el centro libre supera el 55 % del ancho incluso
        // contando la biblioteca de efectos de VFX.
        for espacio in [
            EspacioTrabajo::Motion,
            EspacioTrabajo::Vfx,
            EspacioTrabajo::TresD,
        ] {
            let d = espacio.disposicion();
            let centro = 1.0
                - if d.biblioteca { d.izquierda } else { 0.0 }
                - d.derecha;
            assert!(centro >= 0.55, "{espacio:?}: centro {centro}");
            assert!(d.derecha <= 0.24 && d.superior >= 0.68, "{espacio:?}");
            assert_eq!(d.fila_pistas, 1, "{espacio:?}: pistas bajas");
        }
        assert!(!EspacioTrabajo::Motion.disposicion().biblioteca);
        assert!(!EspacioTrabajo::TresD.disposicion().biblioteca);
        assert!(EspacioTrabajo::Vfx.disposicion().biblioteca);
    }
    #[test]
    fn shell_responsivo_por_espacio_sin_perder_enfasis() {
        use EspacioTrabajo as E;
        // Completo: identidad en los 8 espacios.
        for e in E::TODOS {
            assert_eq!(e.disposicion_responsiva(1600.0, 900.0), e.disposicion(), "{e:?}");
        }
        // Compacto: sin doble visor; biblioteca solo donde manda,
        // inspector solo donde se edita con selección; énfasis igual.
        let montaje = E::Montaje.disposicion_responsiva(1000.0, 700.0);
        assert!(montaje.biblioteca && !montaje.doble_visor && !montaje.inspector);
        let edicion = E::Edicion.disposicion_responsiva(1000.0, 700.0);
        assert!(!edicion.biblioteca && !edicion.inspector);
        assert_eq!(edicion.enfasis, Enfasis::Timeline);
        let color = E::Color.disposicion_responsiva(1000.0, 700.0);
        assert!(!color.biblioteca && color.inspector && color.superior <= 0.62);
        let audio = E::Audio.disposicion_responsiva(1000.0, 700.0);
        assert!(audio.inspector && audio.fila_pistas == 2, "Audio conserva pistas altas");
        let vfx = E::Vfx.disposicion_responsiva(1000.0, 700.0);
        assert!(vfx.biblioteca && vfx.inspector);
        // Mínimo: visor+timeline en todo espacio, énfasis intacto.
        for e in E::TODOS {
            let d = e.disposicion_responsiva(700.0, 500.0);
            assert!(!d.biblioteca && !d.inspector && !d.doble_visor, "{e:?}");
            assert_eq!(d.enfasis, e.disposicion().enfasis, "{e:?}");
            assert!(d.superior <= 0.52 && d.fila_pistas == 1, "{e:?}");
        }
        // Fronteras exactas de modo.
        assert_eq!(ModoResponsivo::de_tamano(1100.0, 620.0), ModoResponsivo::Completo);
        assert_eq!(ModoResponsivo::de_tamano(1099.0, 620.0), ModoResponsivo::Compacto);
        assert_eq!(ModoResponsivo::de_tamano(820.0, 520.0), ModoResponsivo::Compacto);
        assert_eq!(ModoResponsivo::de_tamano(819.0, 520.0), ModoResponsivo::Minimo);
        assert_eq!(ModoResponsivo::de_tamano(1600.0, 519.0), ModoResponsivo::Minimo);
    }
    #[test]
    fn shell_visor_estable_entre_espacios_y_cuantizado() {
        // Mismo ancho/alto/aspecto => mismo alto, sea cual sea el
        // espacio: la función ni siquiera recibe el espacio.
        let alto = alto_visor_estable(800.0, 560.0, 16.0 / 9.0);
        assert_eq!(alto, 448.0);
        assert_eq!(alto % 8.0, 0.0);
        // Microcambio de ancho de panel no mueve el visor.
        assert_eq!(alto_visor_estable(803.0, 560.0, 16.0 / 9.0), alto);
        // Vertical: manda el alto disponible menos cromo/transporte.
        let vertical = alto_visor_estable(800.0, 560.0, 9.0 / 16.0);
        assert!(vertical <= 560.0 - CROMO_VISOR - ALTO_TRANSPORTE);
        assert_eq!(vertical % 8.0, 0.0);
        // Ventana baja: nunca por debajo del mínimo útil ni negativo.
        assert!(alto_visor_estable(800.0, 200.0, 16.0 / 9.0) >= 120.0);
        assert_eq!(ALTO_TRANSPORTE, 40.0);
    }
    #[test]
    fn desktop_sequence_instrument_panel_preserves_timeline_width(){
        for width in [1080.,1280.,1920.,3840.] {
            let (d,max)=instrument_widths(width);
            assert!(260.<=d&&d<=max, "{width}: {d} {max}");
            assert!(width-max>=640., "{width}: timeline {}", width-max);
        }
        // Scopes protagonistas: a 1280 el panel nace en 384
        // (antes 281) y puede crecer a 460 sin ahogar la timeline.
        let (defecto,maximo)=instrument_widths(1280.);
        assert!((defecto-384.).abs()<0.1&&(maximo-460.8).abs()<0.1,"{defecto} {maximo}");
        assert_eq!(instrument_widths(1920.).1,560.);
    }
    #[test]
    fn desktop_sequence_migration_breakpoints_and_upper_bounds() {
        assert!(!wide_layout(egui::vec2(1920.,1080.),false));
        assert!(!wide_layout(egui::vec2(900.,600.),true));
        assert!(!wide_layout(egui::vec2(1280.,619.),true));
        assert!(wide_layout(egui::vec2(1280.,760.),true));
        for h in [440.,600.,632.,850.,1200.] {
            let (d,min,max)=upper_heights(h);
            assert!(min<=d&&d<=max, "{h}: {d} {min} {max}");
            if h>=600. { assert!(h-max>=215.9, "{h}: timeline {}", h-max); }
        }
        // 1280x760: header 96 + status leave ~632; the upper row
        // takes its 58 % instead of being capped far below it.
        let (d,_,max)=upper_heights(632.);
        assert!(d>=360.&&max>=400., "upper {d} max {max}");
    }
    #[test]
    fn desktop_sequence_shell_reserves_center_and_legacy_monitor() {
        for width in [900.0, 1100.0, 1280.0, 1600.0, 1920.0, 3840.0] {
            let w = widths(width);
            assert!(w.left >= 184.0 && w.right >= 200.0, "{width}");
            assert!(w.left <= w.left_max && w.right <= w.right_max, "{width}");
            // Both panels at maximum still leave the centre intact.
            let center = width - w.left_max - w.right_max;
            assert!(center >= center_min(width) - 0.1, "{width}: centre {center}");
            // Defaults are proportional and leave the canvas the
            // majority of the window (was ~51 %, now ~57 %).
            assert!(width - w.left - w.right >= width * 0.52, "{width}");
        }
        assert_eq!(monitor_height_for(500.0, false), 210.0);
        for h in [276.0, 500.0, 800.0, 1200.0] {
            assert!(h - monitor_height_for(h, true) >= 215.9 || h < 400.);
        }
    }
}
