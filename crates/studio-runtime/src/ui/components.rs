//! Componentes de presentación con nombre claro, en la dirección
//! integral final: grafito neutro plano, radios 0-4, sin bordes
//! de relleno ni sombras; la separación la da el valor de la
//! superficie. Cada botón dice su papel por su forma —
//! [`TipoBoton::Primario`] relleno Signal Blue con Paper para LA
//! acción principal, [`TipoBoton::Secundario`] campo grafito sin
//! borde para apoyo, [`TipoBoton::Fantasma`] sin caja para lo
//! discreto y [`TipoBoton::Peligro`] Coral con Ink para lo
//! destructivo. Los secundarios aparecen solo por rol: Signal
//! Lime = disponible/creativo, Coral = advertencia, Lilac =
//! composición; el texto/foco azul usa la variante clara
//! `ACCENT_TEXT` porque el Signal Blue exacto no pasa 4.5 como
//! texto sobre grafito. Las tarjetas se diferencian por icono
//! monolineal, título, una línea de «para qué sirve» y su estado
//! en mayúsculas espaciadas; seleccionada = superficie azul
//! desaturada, sin trazo. Espaciado en la escala 4/8/16/24/32/
//! 48/64 y cifras tabulares. Nada aquí toca journal ni edición.
use crate::desktop_ui::{self, tokens, Rubro};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

/// Papel de un botón. El nombre es el contrato: quien lo usa elige
/// por significado, no por aspecto.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipoBoton {
    /// La acción principal de la vista. Solo debería haber una.
    Primario,
    /// Acción de apoyo, visible pero sin competir con la principal.
    Secundario,
    /// Acción discreta (cancelar, ver más): sin caja hasta pasar por encima.
    Fantasma,
    /// Destructiva o irreversible: borrar, reemplazar, descartar.
    Peligro,
}

/// Aspecto resuelto de un tipo de botón (puro, testeable sin pintar).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EstiloBoton {
    pub relleno: Option<Color32>,
    pub texto: Color32,
    pub borde: Option<Color32>,
    /// Alto en la escala de espaciado: todos 32; el papel lo
    /// dice el relleno, no el tamaño.
    pub alto: f32,
    pub fuente: f32,
    pub fuerte: bool,
}

impl TipoBoton {
    pub fn nombre(self) -> &'static str {
        match self {
            TipoBoton::Primario => "Primario",
            TipoBoton::Secundario => "Secundario",
            TipoBoton::Fantasma => "Fantasma",
            TipoBoton::Peligro => "Peligro",
        }
    }

    /// Para qué sirve, en lenguaje de editor.
    pub fn para_que(self) -> &'static str {
        match self {
            TipoBoton::Primario => "La acción principal de esta vista.",
            TipoBoton::Secundario => "Acción de apoyo, sin competir con la principal.",
            TipoBoton::Fantasma => "Acción discreta: cancelar, cerrar, ver más.",
            TipoBoton::Peligro => "Borra o reemplaza algo: pide atención antes de pulsar.",
        }
    }

    pub fn estilo(self) -> EstiloBoton {
        match self {
            TipoBoton::Primario => EstiloBoton {
                relleno: Some(tokens::PRIMARIO_RELLENO),
                texto: tokens::PRIMARIO_TEXTO,
                borde: None,
                alto: 4.0 * tokens::UNIDAD,
                fuente: tokens::BODY_SIZE,
                fuerte: true,
            },
            TipoBoton::Secundario => EstiloBoton {
                relleno: Some(tokens::FIELD),
                texto: tokens::TEXT,
                borde: None,
                alto: 4.0 * tokens::UNIDAD,
                fuente: tokens::BODY_SIZE,
                fuerte: false,
            },
            TipoBoton::Fantasma => EstiloBoton {
                relleno: None,
                texto: tokens::MUTED,
                borde: None,
                alto: 4.0 * tokens::UNIDAD,
                fuente: tokens::BODY_SIZE,
                fuerte: false,
            },
            TipoBoton::Peligro => EstiloBoton {
                relleno: Some(tokens::PELIGRO_RELLENO),
                texto: tokens::PELIGRO_TEXTO,
                borde: None,
                alto: 4.0 * tokens::UNIDAD,
                fuente: tokens::BODY_SIZE,
                fuerte: true,
            },
        }
    }

    /// Color del anillo de foco: la variante clara del Signal
    /// Blue (legible como trazo fino); peligro avisa en Coral.
    /// El rubro no tiñe el foco: un solo acento principal.
    fn anillo(self, _rubro: Option<Rubro>) -> Color32 {
        match self {
            TipoBoton::Peligro => tokens::CORAL,
            _ => tokens::ACCENT_TEXT,
        }
    }
}

fn mezclar(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

fn con_alpha(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}

/// Progreso hover/foco. `animate_bool` da la rampa de egui;
/// [`desktop_ui::resorte`] la suaviza sin rebote. Con movimiento
/// reducido el estado aparece al instante, igual de visible.
pub fn progreso(ui: &Ui, response: &egui::Response) -> f32 {
    let activo = response.hovered() || response.has_focus();
    let t = ui.ctx().animate_bool(response.id.with("hover-foco"), activo);
    desktop_ui::resorte(t, desktop_ui::reduced_motion())
}

/// Anillo de hover/foco plano: 1 px semitransparente al pasar por
/// encima y 2 px sólidos del acento con foco de teclado. Sin
/// expansión ni glow: el estado se lee, no resplandece.
pub fn pintar_foco(ui: &Ui, rect: Rect, response: &egui::Response, color: Color32, radio: u8) {
    let t = progreso(ui, response).clamp(0.0, 1.0);
    if t <= 0.01 && !response.has_focus() {
        return;
    }
    let p = ui.painter();
    if response.has_focus() {
        p.rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(radio + 1),
            Stroke::new(2.0, color),
            egui::StrokeKind::Outside,
        );
    } else {
        p.rect_stroke(
            rect.expand(1.0),
            egui::CornerRadius::same(radio),
            Stroke::new(1.0, con_alpha(color, (160.0 * t) as u8)),
            egui::StrokeKind::Outside,
        );
    }
}

/// Botón con papel claro. El primario siempre rellena Signal
/// Blue con Paper, sea cual sea el rubro: «Exportar» y «Aplicar
/// color» se reconocen como LA acción por el mismo azul. Sin
/// bordes: el papel lo dice el relleno. `rubro` se conserva en
/// la firma para las superficies existentes.
pub fn boton(
    ui: &mut Ui,
    tipo: TipoBoton,
    rubro: Option<Rubro>,
    enabled: bool,
    label: &str,
) -> egui::Response {
    if !desktop_ui::enabled() {
        return ui.add_enabled(enabled, egui::Button::new(label));
    }
    let estilo = tipo.estilo();
    let fuente = FontId::proportional(estilo.fuente);
    let ancho_texto = ui.painter().layout_no_wrap(label.to_owned(), fuente.clone(), estilo.texto).size().x;
    let padding_x = match tipo {
        TipoBoton::Primario | TipoBoton::Peligro | TipoBoton::Secundario => tokens::ESPACIO_2,
        TipoBoton::Fantasma => tokens::ESPACIO_1 + tokens::MEDIA,
    };
    let ancho = (ancho_texto + 2.0 * padding_x).max(if tipo == TipoBoton::Primario { 120.0 } else { 0.0 });
    let activo = enabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ancho, estilo.alto),
        if activo { Sense::click() } else { Sense::hover() },
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, activo, label)
    });
    let t = if activo { progreso(ui, &response).clamp(0.0, 1.0) } else { 0.0 };
    let p = ui.painter();
    let radio = egui::CornerRadius::same(tokens::CONTROL_RADIUS);
    // Relleno plano sin borde. Hover: secundario sube un paso de
    // grafito; primario/peligro se aclaran hacia Paper lo justo
    // para seguir >= 4.5 con su texto (Paper/Ink, test).
    // Deshabilitado: campo grafito neutro, sin saturación.
    if let Some(base) = estilo.relleno {
        let fill = if activo {
            match tipo {
                TipoBoton::Secundario => mezclar(base, tokens::HOVER, t),
                TipoBoton::Primario => mezclar(base, tokens::PAPER, 0.06 * t),
                TipoBoton::Peligro => mezclar(base, tokens::PAPER, 0.08 * t),
                TipoBoton::Fantasma => base,
            }
        } else {
            tokens::FIELD
        };
        p.rect_filled(rect, radio, fill);
    } else if activo && t > 0.0 {
        // Fantasma: aparece una superficie suave y el subrayado crece.
        p.rect_filled(rect, radio, con_alpha(tokens::HOVER, (255.0 * t) as u8));
        let y = rect.bottom() - tokens::MEDIA;
        let mitad = (ancho_texto / 2.0) * t;
        p.line_segment(
            [Pos2::new(rect.center().x - mitad, y), Pos2::new(rect.center().x + mitad, y)],
            Stroke::new(2.0, tipo.anillo(rubro)),
        );
    }
    if let Some(borde) = estilo.borde {
        let color = if activo { mezclar(borde, tipo.anillo(rubro), t) } else { borde };
        p.rect_stroke(rect, radio, Stroke::new(1.0, color), egui::StrokeKind::Inside);
    }
    let texto = if !activo {
        tokens::DISABLED
    } else if tipo == TipoBoton::Fantasma {
        mezclar(estilo.texto, tokens::TEXT, t)
    } else {
        estilo.texto
    };
    // Texto Paper sobre Signal Blue e Ink sobre Coral: ambos
    // >= 4.5 también en hover (tests de contraste).
    let galley = p.layout_no_wrap(label.to_owned(), fuente, texto);
    let pos = rect.center() - galley.size() / 2.0;
    if estilo.fuerte {
        // Negrita simulada por doble trazo fino: egui no trae peso
        // variable y el primario debe pesar más que el resto.
        p.galley(pos + Vec2::new(0.4, 0.0), galley.clone(), texto);
    }
    p.galley(pos, galley, texto);
    if activo {
        pintar_foco(ui, rect, &response, tipo.anillo(rubro), tokens::CONTROL_RADIUS);
    }
    response
}

/// Compatibilidad: las llamadas existentes dicen primario o no;
/// ahora eso se traduce al sistema con nombre.
pub fn action(ui: &mut Ui, enabled: bool, label: impl Into<egui::WidgetText>, primary: bool) -> egui::Response {
    let texto = label.into().text().to_owned();
    boton(
        ui,
        if primary { TipoBoton::Primario } else { TipoBoton::Secundario },
        None,
        enabled,
        &texto,
    )
}

/// Pestaña de texto sin caja: la activa se lee por texto Paper y
/// subrayado de acento; la inactiva, en gris. Es la forma de las
/// pestañas del panel izquierdo, el visor y el inspector: una fila
/// de palabras, sin tarjetas ni rellenos compitiendo con la imagen.
/// `marca` pinta el punto de recomendación sin añadir texto.
pub fn pestana_texto(
    ui: &mut Ui,
    activa: bool,
    etiqueta: &str,
    alto: f32,
    fuente: f32,
    marca: bool,
) -> egui::Response {
    let font = FontId::proportional(fuente);
    let ancho = ui
        .painter()
        .layout_no_wrap(etiqueta.to_owned(), font.clone(), tokens::TEXT)
        .size()
        .x;
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ancho + 2.0, alto),
        if ui.is_enabled() {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            activa,
            etiqueta,
        )
    });
    let p = ui.painter();
    let color = if !ui.is_enabled() {
        tokens::DISABLED
    } else if activa || response.hovered() || response.has_focus() {
        tokens::TEXT
    } else {
        tokens::MUTED
    };
    p.text(
        Pos2::new(rect.left() + 1.0, rect.center().y - 1.0),
        egui::Align2::LEFT_CENTER,
        etiqueta,
        font,
        color,
    );
    if activa {
        p.line_segment(
            [
                Pos2::new(rect.left(), rect.bottom() - 1.0),
                Pos2::new(rect.right(), rect.bottom() - 1.0),
            ],
            Stroke::new(2.0, tokens::ACCENT_TEXT),
        );
    } else if response.has_focus() {
        p.line_segment(
            [
                Pos2::new(rect.left(), rect.bottom() - 1.0),
                Pos2::new(rect.right(), rect.bottom() - 1.0),
            ],
            Stroke::new(1.0, tokens::MUTED),
        );
    }
    if marca {
        p.circle_filled(
            Pos2::new(rect.right() - 1.0, rect.top() + 4.0),
            2.5,
            tokens::ACCENT_TEXT,
        );
    }
    response
}

/// Ancho máximo de cualquier menú desplegable: un menú es una
/// lista corta junto a su botón, nunca una banda que abarque la
/// pantalla. En ventanas estrechas cede hasta dejar margen.
pub const ANCHO_MAX_MENU: f32 = 320.0;
/// Alto máximo de un menú antes de desplazar su contenido.
pub const ALTO_MAX_MENU: f32 = 480.0;

/// Tamaño acotado de un menú para una pantalla dada: como mucho
/// 320×480 y siempre con margen respecto a la ventana, también
/// en ventanas estrechas o bajas (nunca abarca la pantalla).
pub fn tamano_max_menu(pantalla: Vec2) -> Vec2 {
    Vec2::new(
        ANCHO_MAX_MENU.min((pantalla.x - 24.0).max(120.0)),
        ALTO_MAX_MENU
            .min(pantalla.y * 0.72)
            .max(120.0_f32.min(pantalla.y)),
    )
}

/// Contenido de menú acotado, único para toda la superficie
/// (texto, botón, Más y sus submenús, combos y contextuales):
/// ancho máximo con texto que envuelve (una etiqueta larga se
/// parte en dos líneas, no estira el menú hasta el borde) y
/// scroll vertical propio; lo que no cabe se desplaza dentro
/// del menú, sin tapar el visor ni la línea de tiempo.
pub fn menu_acotado<R>(ui: &mut Ui, contenido: impl FnOnce(&mut Ui) -> R) -> R {
    menu_acotado_hasta(ui, ALTO_MAX_MENU, contenido)
}

/// Como [`menu_acotado`], con un alto máximo más corto para
/// espacios que lo piden (Motion/VFX/3D: 280).
pub fn menu_acotado_hasta<R>(
    ui: &mut Ui,
    alto_max: f32,
    contenido: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut max = tamano_max_menu(ui.ctx().screen_rect().size());
    max.y = max.y.min(alto_max);
    ui.set_max_width(max.x);
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    egui::ScrollArea::vertical()
        .max_height(max.y)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_max_width(max.x);
            contenido(ui)
        })
        .inner
}

/// Menú de texto sin caja (Guías, Calidad): palabra en gris que se
/// aclara al pasar, sin botón dibujado. El contenido es el menú
/// real, siempre acotado por [`menu_acotado`].
pub fn menu_texto<R>(
    ui: &mut Ui,
    etiqueta: &str,
    alto: f32,
    contenido: impl FnOnce(&mut Ui) -> R,
) -> egui::Response {
    egui::menu::menu_custom_button(
        ui,
        egui::Button::new(RichText::new(etiqueta).size(12.5).color(tokens::MUTED))
            .frame(false)
            .min_size(Vec2::new(0.0, alto)),
        |ui| menu_acotado(ui, contenido),
    )
    .response
}

/// Menú con botón discreto (Estilos, + Control en Color): mismo
/// contenido acotado que [`menu_texto`], sin caja grande ni azul.
pub fn menu_boton_acotado<R>(
    ui: &mut Ui,
    etiqueta: &str,
    contenido: impl FnOnce(&mut Ui) -> R,
) {
    egui::menu::menu_custom_button(
        ui,
        egui::Button::new(RichText::new(etiqueta).size(12.5).color(tokens::TEXT))
            .frame(false)
            .min_size(Vec2::new(0.0, 26.0)),
        |ui| menu_acotado(ui, contenido),
    );
}

#[test]
fn menus_nunca_abarcan_la_pantalla() {
    for pantalla in [
        Vec2::new(3840.0, 2160.0),
        Vec2::new(1920.0, 1080.0),
        Vec2::new(1280.0, 768.0),
        Vec2::new(800.0, 600.0),
        Vec2::new(360.0, 480.0),
    ] {
        let limites = tamano_max_menu(pantalla);
        assert!(limites.x <= 320.0 && limites.x < pantalla.x, "{pantalla:?}");
        assert!(limites.y <= 480.0 && limites.y < pantalla.y, "{pantalla:?}");
        assert!(limites.x >= 120.0 && limites.y >= 120.0, "{pantalla:?}");
    }
}

/// Separador vertical fino entre grupos de una barra de iconos.
pub fn separador_vertical(ui: &mut Ui, alto: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(9.0, alto), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.center().x, rect.top() + 4.0),
            Pos2::new(rect.center().x, rect.bottom() - 4.0),
        ],
        Stroke::new(1.0, tokens::BORDER),
    );
}

/// Iconos dibujados con vectores (sin fuentes ni imágenes): cada
/// rubro se reconoce por silueta además de por color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icono {
    Video,
    Color,
    Audio,
    Graficos,
    TresD,
    Entrega,
    Mascara,
    Movimiento,
    Todo,
}

impl Icono {
    pub fn de_rubro(rubro: Rubro) -> Icono {
        match rubro {
            Rubro::Video => Icono::Video,
            Rubro::Color => Icono::Color,
            Rubro::Audio => Icono::Audio,
            Rubro::Graficos => Icono::Graficos,
            Rubro::TresD => Icono::TresD,
            Rubro::Entrega => Icono::Entrega,
        }
    }
}

/// Dibuja el icono centrado en `rect` (se usa el cuadrado interior).
pub fn dibujar_icono(p: &egui::Painter, rect: Rect, icono: Icono, color: Color32) {
    let lado = rect.width().min(rect.height());
    let r = Rect::from_center_size(rect.center(), Vec2::splat(lado));
    let (x0, y0, x1) = (r.left(), r.top(), r.right());
    let c = r.center();
    // Monolineal: un solo grosor de trazo para todo el icono.
    let trazo = Stroke::new((lado / 16.0).clamp(1.25, 1.75), color);
    let pt = |fx: f32, fy: f32| Pos2::new(x0 + fx * lado, y0 + fy * lado);
    match icono {
        Icono::Video => {
            // Marco de fotograma con perforaciones + play.
            p.rect_stroke(r.shrink(lado * 0.06), 2.0, trazo, egui::StrokeKind::Inside);
            for i in 0..3 {
                let y = y0 + lado * (0.22 + 0.28 * i as f32);
                p.line_segment([Pos2::new(x0 + lado * 0.14, y), Pos2::new(x0 + lado * 0.22, y)], trazo);
                p.line_segment([Pos2::new(x1 - lado * 0.22, y), Pos2::new(x1 - lado * 0.14, y)], trazo);
            }
            p.add(egui::Shape::closed_line(
                vec![pt(0.42, 0.34), pt(0.42, 0.66), pt(0.68, 0.5)],
                trazo,
            ));
        }
        Icono::Color => {
            // Tres círculos que se cruzan (mezcla de luz) + punto central.
            for (fx, fy) in [(0.5, 0.34), (0.35, 0.62), (0.65, 0.62)] {
                p.circle_stroke(pt(fx, fy), lado * 0.24, trazo);
            }
            p.circle_filled(c + Vec2::new(0.0, lado * 0.04), lado * 0.06, color);
        }
        Icono::Audio => {
            // Onda: barras de distinta altura sobre el eje.
            for (i, h) in [0.3_f32, 0.62, 1.0, 0.62, 0.3].iter().enumerate() {
                let x = x0 + lado * (0.16 + 0.17 * i as f32);
                let mitad = lado * 0.36 * h;
                p.line_segment(
                    [Pos2::new(x, c.y - mitad), Pos2::new(x, c.y + mitad)],
                    trazo,
                );
            }
        }
        Icono::Graficos => {
            // Destello de Motion Graphics + marco de título.
            p.rect_stroke(
                Rect::from_min_max(pt(0.1, 0.55), pt(0.72, 0.9)),
                2.0,
                trazo,
                egui::StrokeKind::Inside,
            );
            let s = pt(0.68, 0.32);
            let d = lado * 0.24;
            p.add(egui::Shape::closed_line(
                vec![
                    s + Vec2::new(0.0, -d),
                    s + Vec2::new(d * 0.28, -d * 0.28),
                    s + Vec2::new(d, 0.0),
                    s + Vec2::new(d * 0.28, d * 0.28),
                    s + Vec2::new(0.0, d),
                    s + Vec2::new(-d * 0.28, d * 0.28),
                    s + Vec2::new(-d, 0.0),
                    s + Vec2::new(-d * 0.28, -d * 0.28),
                ],
                trazo,
            ));
        }
        Icono::TresD => {
            // Cubo isométrico: hexágono + Y interior.
            let esquinas: Vec<Pos2> = (0..6)
                .map(|i| {
                    let a = std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 3.0;
                    c + Vec2::new(a.cos(), -a.sin()) * lado * 0.42
                })
                .collect();
            for i in 0..6 {
                p.line_segment([esquinas[i], esquinas[(i + 1) % 6]], trazo);
            }
            for i in [0usize, 2, 4] {
                p.line_segment([c, esquinas[i]], trazo);
            }
        }
        Icono::Entrega => {
            // Caja de máster con flecha que sale: entregar.
            p.rect_stroke(
                Rect::from_min_max(pt(0.14, 0.42), pt(0.86, 0.9)),
                2.0,
                trazo,
                egui::StrokeKind::Inside,
            );
            p.line_segment([pt(0.14, 0.58), pt(0.86, 0.58)], trazo);
            p.line_segment([pt(0.5, 0.42), pt(0.5, 0.12)], trazo);
            p.line_segment([pt(0.34, 0.26), pt(0.5, 0.1)], trazo);
            p.line_segment([pt(0.66, 0.26), pt(0.5, 0.1)], trazo);
        }
        Icono::Mascara => {
            // Marco discontinuo (selección) con sujeto dentro.
            let m = r.shrink(lado * 0.1);
            let paso = lado * 0.16;
            let mut x = m.left();
            while x < m.right() {
                let fin = (x + paso * 0.6).min(m.right());
                p.line_segment([Pos2::new(x, m.top()), Pos2::new(fin, m.top())], trazo);
                p.line_segment([Pos2::new(x, m.bottom()), Pos2::new(fin, m.bottom())], trazo);
                x += paso;
            }
            let mut y = m.top();
            while y < m.bottom() {
                let fin = (y + paso * 0.6).min(m.bottom());
                p.line_segment([Pos2::new(m.left(), y), Pos2::new(m.left(), fin)], trazo);
                p.line_segment([Pos2::new(m.right(), y), Pos2::new(m.right(), fin)], trazo);
                y += paso;
            }
            p.circle_stroke(c, lado * 0.18, trazo);
        }
        Icono::Movimiento => {
            // Órbita con punto y flecha: algo se mueve en el espacio.
            let puntos: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = i as f32 / 24.0 * std::f32::consts::TAU;
                    c + Vec2::new(a.cos() * lado * 0.42, a.sin() * lado * 0.2)
                })
                .collect();
            for par in puntos.windows(2) {
                p.line_segment([par[0], par[1]], trazo);
            }
            p.circle_filled(pt(0.82, 0.36), lado * 0.06, color);
            p.circle_stroke(c, lado * 0.12, trazo);
        }
        Icono::Todo => {
            for (fx, fy) in [(0.14, 0.14), (0.56, 0.14), (0.14, 0.56), (0.56, 0.56)] {
                p.rect_stroke(
                    Rect::from_min_size(pt(fx, fy), Vec2::splat(lado * 0.3)),
                    2.0,
                    trazo,
                    egui::StrokeKind::Inside,
                );
            }
        }
    }
}

/// Estado visible de una tarjeta: se lee sin abrirla.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EstadoTarjeta {
    /// Se puede usar ahora.
    Disponible,
    /// Está en uso en la selección actual.
    Activo,
    /// Ya aplicado al clip/proyecto.
    Aplicado,
    /// No se puede usar; el motivo se dice, no se esconde.
    NoDisponible(&'static str),
}

impl EstadoTarjeta {
    pub fn etiqueta(self) -> &'static str {
        match self {
            EstadoTarjeta::Disponible => "Disponible",
            EstadoTarjeta::Activo => "En uso",
            EstadoTarjeta::Aplicado => "Aplicado",
            EstadoTarjeta::NoDisponible(_) => "No disponible",
        }
    }

    /// Color por rol del estado: Lime disponible, azul claro en
    /// uso (principal), Paper aplicado, Coral no disponible.
    fn color(self, _rubro: Rubro) -> Color32 {
        match self {
            EstadoTarjeta::Disponible => tokens::SIGNAL_LIME,
            EstadoTarjeta::Activo => tokens::ACCENT_TEXT,
            EstadoTarjeta::Aplicado => tokens::TEXT,
            EstadoTarjeta::NoDisponible(_) => tokens::CORAL,
        }
    }

    fn usable(self) -> bool {
        !matches!(self, EstadoTarjeta::NoDisponible(_))
    }
}

/// Alto de tarjeta (icono 48 + aire, en la escala 4-64).
pub const ALTO_TARJETA: f32 = 10.0 * tokens::UNIDAD;

fn truncar(texto: &str, max_caracteres: usize) -> String {
    if texto.chars().count() <= max_caracteres {
        return texto.to_owned();
    }
    let corte: String = texto.chars().take(max_caracteres.saturating_sub(1)).collect();
    format!("{}…", corte.trim_end())
}

/// Tarjeta de efecto/herramienta: panel grafito plano sin borde,
/// icono monolineal en el color de rol del rubro, título, una
/// línea de «para qué sirve» y estado. Pulsable solo si está
/// disponible; seleccionada se marca con la superficie azul
/// desaturada del acento principal.
#[allow(dead_code)] // sistema nuevo: lo cablean las superficies
pub fn tarjeta_efecto(
    ui: &mut Ui,
    rubro: Rubro,
    titulo: &str,
    descripcion: &str,
    estado: EstadoTarjeta,
    seleccionada: bool,
) -> egui::Response {
    tarjeta(ui, rubro, Icono::de_rubro(rubro), titulo, descripcion, estado, seleccionada)
}

/// Tarjeta de un rubro entero (entrar a Video, Color, 3D…): usa el
/// nombre y el «para qué» del propio rubro.
#[allow(dead_code)] // sistema nuevo: lo cablean las superficies
pub fn tarjeta_rubro(
    ui: &mut Ui,
    rubro: Rubro,
    estado: EstadoTarjeta,
    seleccionada: bool,
) -> egui::Response {
    tarjeta(ui, rubro, Icono::de_rubro(rubro), rubro.nombre(), rubro.para_que(), estado, seleccionada)
}

fn tarjeta(
    ui: &mut Ui,
    rubro: Rubro,
    icono: Icono,
    titulo: &str,
    descripcion: &str,
    estado: EstadoTarjeta,
    seleccionada: bool,
) -> egui::Response {
    if !desktop_ui::enabled() {
        let etiqueta = format!("{titulo} — {descripcion} ({})", estado.etiqueta());
        return ui.add_enabled(estado.usable(), egui::Button::new(etiqueta));
    }
    let ancho = ui.available_width().max(160.0);
    let usable = estado.usable() && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::new(ancho, ALTO_TARJETA),
        if usable { Sense::click() } else { Sense::hover() },
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, usable, seleccionada, titulo)
    });
    let t = if usable { progreso(ui, &response).clamp(0.0, 1.0) } else { 0.0 };
    let p = ui.painter();
    let radio = egui::CornerRadius::same(tokens::PANEL_RADIUS);
    // Sin borde ni línea de territorio: seleccionada = superficie
    // del acento principal; hover sube un paso de grafito.
    let base = if seleccionada { tokens::ACCENT_SURFACE } else { tokens::PANEL };
    p.rect_filled(rect, radio, mezclar(base, tokens::HOVER, 0.35 * t));
    // Icono monolineal en su caja plana.
    let caja = Rect::from_min_size(
        Pos2::new(rect.left() + tokens::ESPACIO_2, rect.center().y - tokens::ESPACIO_3),
        Vec2::splat(6.0 * tokens::UNIDAD),
    );
    p.rect_filled(caja, egui::CornerRadius::same(tokens::CONTROL_RADIUS), rubro.superficie());
    dibujar_icono(
        p,
        caja.shrink(tokens::ESPACIO_1),
        icono,
        if usable { rubro.color() } else { tokens::DISABLED },
    );
    // Título + descripción de una línea.
    let x_texto = caja.right() + tokens::ESPACIO_2;
    let ancho_texto = (rect.right() - tokens::ESPACIO_2 - x_texto).max(40.0);
    let max_desc = ((ancho_texto / (tokens::SMALL_SIZE * 0.52)) as usize).max(8);
    let color_titulo = if usable { tokens::TEXT } else { tokens::DISABLED };
    p.text(
        Pos2::new(x_texto, rect.top() + tokens::ESPACIO_2),
        egui::Align2::LEFT_TOP,
        truncar(titulo, max_desc),
        FontId::proportional(tokens::HEADING_SIZE),
        color_titulo,
    );
    p.text(
        Pos2::new(x_texto, rect.top() + tokens::ESPACIO_2 + tokens::ESPACIO_3),
        egui::Align2::LEFT_TOP,
        truncar(descripcion, max_desc),
        FontId::proportional(tokens::SMALL_SIZE),
        tokens::MUTED,
    );
    // Estado: punto + etiqueta, abajo a la derecha del texto.
    let color_estado = estado.color(rubro);
    let y_estado = rect.bottom() - tokens::ESPACIO_2;
    p.circle_filled(Pos2::new(x_texto + tokens::MEDIA, y_estado - tokens::MEDIA), 4.0, color_estado);
    p.text(
        Pos2::new(x_texto + tokens::ESPACIO_2, y_estado),
        egui::Align2::LEFT_BOTTOM,
        desktop_ui::etiqueta_espaciada(estado.etiqueta()),
        FontId::proportional(tokens::SMALL_SIZE),
        color_estado,
    );
    if usable {
        pintar_foco(ui, rect, &response, tokens::ACCENT_TEXT, tokens::PANEL_RADIUS);
    }
    match estado {
        EstadoTarjeta::NoDisponible(motivo) => response.on_hover_text(motivo),
        _ => response.on_hover_text(format!("{titulo}: {descripcion}")),
    }
}

/// Superficie de un rubro: panel plano opaco con el tinte de rol
/// desaturado y margen amplio (espacio negativo), sin borde ni
/// línea superior. Para agrupar controles del mismo territorio
/// sin caja genérica.
pub fn superficie_rubro<R>(
    ui: &mut Ui,
    rubro: Rubro,
    body: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    if !desktop_ui::enabled() {
        return egui::Frame::group(ui.style()).show(ui, body);
    }
    egui::Frame::new()
        .fill(rubro.superficie())
        .corner_radius(egui::CornerRadius::same(tokens::PANEL_RADIUS))
        .inner_margin(egui::Margin::same(tokens::PANEL_PADDING as i8))
        .show(ui, body)
}

/// Encabezado de rubro: icono monolineal + nombre en mayúsculas
/// espaciadas + para qué sirve. Es lo que se lee al entrar a un
/// territorio; sin guías técnicas en la cabecera.
#[allow(dead_code)] // sistema nuevo: lo cablean las superficies
pub fn encabezado_rubro(ui: &mut Ui, rubro: Rubro) {
    if !desktop_ui::enabled() {
        ui.heading(rubro.nombre());
        ui.small(rubro.para_que());
        return;
    }
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(4.0 * tokens::UNIDAD), Sense::hover());
        dibujar_icono(ui.painter(), rect, Icono::de_rubro(rubro), rubro.color());
        ui.vertical(|ui| {
            ui.label(RichText::new(desktop_ui::etiqueta_espaciada(rubro.nombre())).size(tokens::HEADING_SIZE).strong().color(tokens::TEXT));
            ui.label(RichText::new(rubro.para_que()).size(tokens::SMALL_SIZE).color(tokens::MUTED));
        });
    });
}

#[allow(dead_code)] // sistema nuevo: lo cablean las superficies
pub fn titulo(ui: &mut Ui, label: &str) -> egui::Response {
    if desktop_ui::enabled() {
        ui.label(RichText::new(label).size(tokens::TITLE_SIZE).strong().color(tokens::TEXT))
    } else {
        ui.heading(label)
    }
}

pub fn heading(ui: &mut Ui, label: &str) -> egui::Response {
    if desktop_ui::enabled() {
        ui.label(RichText::new(label).size(tokens::HEADING_SIZE).strong().color(tokens::TEXT))
    } else {
        ui.heading(label)
    }
}

/// Número tabular: cifras de ancho fijo para valores que cambian.
#[allow(dead_code)] // sistema nuevo: lo cablean las superficies
pub fn numero_tabular(ui: &mut Ui, texto: impl Into<String>) -> egui::Response {
    if desktop_ui::enabled() {
        ui.label(RichText::new(texto.into()).font(desktop_ui::tabular(tokens::BODY_SIZE)).color(tokens::TEXT))
    } else {
        ui.label(texto.into())
    }
}

pub fn time_readout(ui: &mut Ui, text: String) -> egui::Response {
    if desktop_ui::enabled() {
        // Cifras tabulares en Paper: el azul es para el cabezal
        // y el estado activo, no para decorar el timecode.
        ui.label(
            RichText::new(text)
                .font(desktop_ui::tabular(tokens::TIMECODE_SIZE))
                .color(tokens::TEXT),
        )
    } else {
        ui.label(text)
    }
}

fn tint(base: Color32, color: Color32) -> Color32 {
    // 15% del color de rol sobre el campo: clips planos
    // desaturados (el rol se lee sin saturar la línea de tiempo
    // ni teñir el juicio de color); independiente del fondo.
    let mix = |a: u8, b: u8| ((u16::from(a) * 85 + u16::from(b) * 15 + 50) / 100) as u8;
    Color32::from_rgb(mix(base.r(), color.r()), mix(base.g(), color.g()), mix(base.b(), color.b()))
}

fn clip_palette(restyle: bool, selected: bool, legacy: Color32, role: Color32) -> (Color32, Option<Color32>) {
    if !restyle { return (legacy, None); }
    // Sin borde en reposo; seleccionado lleva el trazo de la
    // variante clara del acento principal (legible sobre el clip).
    (tint(tokens::FIELD, role), selected.then_some(tokens::ACCENT_TEXT))
}

pub fn paint_clip(painter: &egui::Painter, rect: egui::Rect, selected: bool, legacy: Color32, role: Color32) {
    let (fill, border) = clip_palette(desktop_ui::enabled(), selected, legacy, role);
    painter.rect_filled(rect, f32::from(tokens::CONTROL_RADIUS), fill);
    if let Some(border) = border {
        painter.rect_stroke(rect, f32::from(tokens::CONTROL_RADIUS), Stroke::new(1.5, border), egui::StrokeKind::Inside);
    }
}

/// Cabezal: Signal Blue exacto, uno de los pocos sitios del
/// acento principal como marca gráfica (no texto).
pub fn playhead() -> Color32 {
    if desktop_ui::enabled() { tokens::ACCENT } else { Color32::from_rgb(227, 185, 117) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_sequence_components_keep_role_and_legacy_paint() {
        let legacy = Color32::from_rgb(90, 101, 144);
        assert_eq!(clip_palette(false, true, legacy, tokens::VIDEO), (legacy, None));
        let (fill, border) = clip_palette(true, false, legacy, tokens::VIDEO);
        // En reposo sin borde; seleccionado, trazo azul claro.
        assert_eq!(border, None);
        assert_eq!(clip_palette(true, true, legacy, tokens::VIDEO), (fill, Some(tokens::ACCENT_TEXT)));
        assert_ne!(fill, tokens::VIDEO);
        assert_ne!(fill, tokens::FIELD);
    }

    #[test]
    fn botones_con_nombre_y_forma_distinta() {
        let primario = TipoBoton::Primario.estilo();
        let secundario = TipoBoton::Secundario.estilo();
        let fantasma = TipoBoton::Fantasma.estilo();
        let peligro = TipoBoton::Peligro.estilo();
        // Primario: relleno Signal Blue exacto, texto Paper, fuerte.
        assert_eq!(primario.relleno, Some(tokens::SIGNAL_BLUE));
        assert_eq!(primario.texto, tokens::PAPER);
        assert_eq!(primario.borde, None);
        assert_eq!(primario.alto, secundario.alto);
        assert!(primario.fuerte && !secundario.fuerte);
        // Secundario: campo grafito plano sin borde ni acento.
        assert_eq!(secundario.borde, None);
        assert_eq!(secundario.relleno, Some(tokens::FIELD));
        // Fantasma: sin caja ni borde.
        assert_eq!(fantasma.relleno, None);
        assert_eq!(fantasma.borde, None);
        // Peligro: Coral con Ink, inconfundible con el primario.
        assert_eq!(peligro.relleno, Some(tokens::CORAL));
        assert_eq!(peligro.texto, tokens::INK);
        assert_eq!(peligro.borde, None);
        assert_ne!(peligro.relleno, primario.relleno);
        // Foco por rol: azul claro; peligro, Coral.
        assert_eq!(TipoBoton::Primario.anillo(None), tokens::ACCENT_TEXT);
        assert_eq!(TipoBoton::Peligro.anillo(None), tokens::CORAL);
        // Ningún par comparte forma completa: no son «todos iguales».
        let estilos = [primario, secundario, fantasma, peligro];
        for (i, a) in estilos.iter().enumerate() {
            for b in &estilos[i + 1..] {
                assert_ne!(a, b);
            }
            assert!(tokens::ESPACIADO.contains(&a.alto), "alto fuera de la escala 4-64");
        }
        for tipo in [TipoBoton::Primario, TipoBoton::Secundario, TipoBoton::Fantasma, TipoBoton::Peligro] {
            assert!(!tipo.nombre().is_empty() && tipo.para_que().len() > 15);
        }
    }

    #[test]
    fn tarjetas_por_rubro_icono_estado_y_escala() {
        // Cada rubro, su silueta: efectos y 3D no se confunden.
        let iconos: Vec<Icono> = Rubro::TODOS.iter().map(|r| Icono::de_rubro(*r)).collect();
        for (i, a) in iconos.iter().enumerate() {
            assert!(!iconos[i + 1..].contains(a), "icono repetido");
        }
        assert_ne!(Icono::de_rubro(Rubro::Graficos), Icono::de_rubro(Rubro::TresD));
        assert_eq!(ALTO_TARJETA % tokens::UNIDAD, 0.0);
        // Estados con etiqueta llana; no disponible dice el motivo.
        assert_eq!(EstadoTarjeta::Disponible.etiqueta(), "Disponible");
        assert_eq!(EstadoTarjeta::Activo.etiqueta(), "En uso");
        assert_eq!(EstadoTarjeta::Aplicado.etiqueta(), "Aplicado");
        assert!(!EstadoTarjeta::NoDisponible("falta el material").usable());
        assert!(EstadoTarjeta::Disponible.usable());
        // Color de estado solo por rol.
        assert_eq!(EstadoTarjeta::Disponible.color(Rubro::Video), tokens::SIGNAL_LIME);
        assert_eq!(EstadoTarjeta::Activo.color(Rubro::Video), tokens::ACCENT_TEXT);
        assert_eq!(EstadoTarjeta::Aplicado.color(Rubro::Video), tokens::PAPER);
        assert_eq!(EstadoTarjeta::NoDisponible("x").color(Rubro::Video), tokens::CORAL);
        // Descripción de una línea: se trunca con elipsis, no desborda.
        assert_eq!(truncar("corta", 10), "corta");
        let larga = truncar("una descripción demasiado larga para la tarjeta", 12);
        assert!(larga.chars().count() <= 12 && larga.ends_with('…'));
    }

    fn luminancia(c: Color32) -> f64 {
        fn lineal(v: u8) -> f64 {
            let x = f64::from(v) / 255.0;
            if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
        }
        0.2126 * lineal(c.r()) + 0.7152 * lineal(c.g()) + 0.0722 * lineal(c.b())
    }

    fn contraste(fg: Color32, bg: Color32) -> f64 {
        let (a, b) = (luminancia(fg), luminancia(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn botones_contraste_en_reposo_hover_y_deshabilitado() {
        // Los rellenos reales de `boton`, incluido el hover que
        // aclara hacia Paper y el deshabilitado grafito neutro.
        let primario = TipoBoton::Primario.estilo();
        let peligro = TipoBoton::Peligro.estilo();
        let pares = [
            (primario.texto, primario.relleno.unwrap()),
            (primario.texto, mezclar(tokens::SIGNAL_BLUE, tokens::PAPER, 0.06)),
            (peligro.texto, peligro.relleno.unwrap()),
            (peligro.texto, mezclar(tokens::CORAL, tokens::PAPER, 0.08)),
            (tokens::TEXT, tokens::FIELD),
            (tokens::TEXT, tokens::HOVER),
            (tokens::MUTED, tokens::PANEL),
            (tokens::DISABLED, tokens::FIELD),
            // Texto Paper sobre clip teñido al 15% con el rol más
            // luminoso (Lime) y con Lilac.
            (tokens::PAPER, tint(tokens::FIELD, tokens::SIGNAL_LIME)),
            (tokens::PAPER, tint(tokens::FIELD, tokens::LILAC)),
        ];
        for (fg, bg) in pares {
            assert!(contraste(fg, bg) >= 4.5, "{fg:?} sobre {bg:?}: {:.2}", contraste(fg, bg));
        }
    }

    #[test]
    fn menu_nunca_abarca_la_pantalla_y_desplaza() {
        // Acotado puro: ni en pantalla grande ni en ventana estrecha.
        assert_eq!(tamano_max_menu(Vec2::new(1920., 1080.)), Vec2::new(320., 480.));
        let estrecha = tamano_max_menu(Vec2::new(360., 500.));
        assert!(estrecha.x <= 336. && estrecha.y <= 360., "{estrecha:?}");
        // Pintado real: etiqueta larguísima y lista larga; el menú
        // abierto envuelve el texto y no pasa del ancho máximo.
        let ctx = egui::Context::default();
        crate::desktop_ui::apply(&ctx);
        let mut draw = |events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280., 700.))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        menu_texto(ui, "Más", 28., |ui| {
                            let _ = ui.button(
                                "Una opción con una etiqueta larguísima que antes estiraba el menú hasta abarcar toda la pantalla de lado a lado sin envolver nunca",
                            );
                            for n in 0..60 {
                                let _ = ui.button(format!("Opción {n}"));
                            }
                        });
                    });
                },
            )
        };
        let salida = draw(vec![]);
        let pos = salida
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == "Más" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("botón Más pintado");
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
        let abierto = draw(vec![]);
        let textos: Vec<_> = abierto
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) => Some((t.pos, t.galley.size(), t.galley.text())),
                _ => None,
            })
            .collect();
        assert!(
            textos.iter().any(|(_, _, t)| t.contains("etiqueta larguísima")),
            "el menú no se abrió: {:?}",
            textos.iter().map(|(_, _, t)| t).collect::<Vec<_>>()
        );
        for (pos, size, texto) in &textos {
            assert!(
                size.x <= ANCHO_MAX_MENU,
                "texto de menú de {} px: {texto}",
                size.x
            );
            assert!(pos.x + size.x <= 1280., "texto fuera de pantalla: {texto}");
        }
        // La caja del menú (formas bajo el botón) tampoco abarca:
        // su ancho total queda dentro del máximo más el marco.
        let caja = abierto
            .shapes
            .iter()
            .map(|c| c.shape.visual_bounding_rect())
            .filter(|r| r.top() > 28. && r.is_finite())
            .fold(Rect::NOTHING, |acc, r| acc.union(r));
        assert!(
            caja.width() <= ANCHO_MAX_MENU + 24.,
            "menú de {} px de ancho",
            caja.width()
        );
        assert!(
            caja.height() <= ALTO_MAX_MENU + 24.,
            "menú de {} px de alto sin scroll",
            caja.height()
        );
    }
}
